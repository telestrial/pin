import { channelKeyFromBase64 } from '../../core/crypto'
import type { SiaClient } from '../../core/siaClient'
import type { BlockAction, UnblockAction } from '../../stores/actionQueue'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'
import { endorsedItemFor, usePinStore } from '../../stores/pin'
import { requestAccess } from '../access'
import { unwatchOneChannel, watchOneChannel } from '../channelWatch'
import { repostInChannel, unrepostFromChannel } from '../channelWrites'
import {
  deleteEndorsement,
  referenceAuthorFor,
  writeEndorsement,
} from '../engagement'
import { flushSettingsBestEffort } from '../hooks/useSettingsSync'
import { removeMember } from '../members'
import { blockPerson, setModeration } from '../moderation'
import { targetOf } from '../repost'

// Blocking a person and lifting a block, as resumable actions.
//
// RELIABLE LEG FIRST, as every withdrawal here goes: the block record lands before anything
// else, so the Curator stops taking them in and stops counting them the moment it does —
// and then the local relations come off (follows, likes, pin records), and only then the
// flaky leg behind them: republishing channels without the reposts, re-keying the channels
// they were removed from, and telling theirs this identity has left.
//
// Every step is named and recorded when it lands, so a resume skips what is done. Each is
// also safe to repeat on its own, which is what covers the gap between a step landing and
// its name being recorded.

export type BlockContext = {
  client: SiaClient | null
  appKeyHex: string
  setPhase: (phase: string, progress?: number) => void
  markStep: (step: string) => void
}

/** Run each named step not already done, in order, recording each as it lands. */
async function steps(
  done: readonly string[],
  ctx: BlockContext,
  list: { name: string; phase: string; run: () => Promise<void> }[],
): Promise<void> {
  for (const [i, s] of list.entries()) {
    if (done.includes(s.name)) continue
    ctx.setPhase(s.phase, Math.round((i / list.length) * 100))
    await s.run()
    ctx.markStep(s.name)
  }
}

function channelOf(channelID: string): {
  channelID: string
  channelKey: string
} {
  const owned = useAuthStore
    .getState()
    .myChannels.find((c) => c.channelID === channelID)
  if (!owned) throw new Error(`not a channel of yours: ${channelID}`)
  return { channelID, channelKey: owned.channelKey }
}

function needsClient(ctx: BlockContext): SiaClient {
  if (!ctx.client) throw new Error('Not connected to Sia yet')
  return ctx.client
}

export async function runBlock(
  action: BlockAction,
  ctx: BlockContext,
): Promise<void> {
  const { did, at, undo } = action.intent
  const done = action.ledger.done ?? []
  const hex = ctx.appKeyHex

  await steps(done, ctx, [
    {
      name: 'block',
      phase: 'Blocking',
      run: async () => {
        await blockPerson(hex, did, undo, at)
      },
    },
    {
      name: 'follows',
      phase: 'Unfollowing',
      run: async () => {
        const auth = useAuthStore.getState()
        if (undo.person) auth.removeHandleFollow(did)
        for (const edge of undo.follows) auth.removeFollow(edge.channelID)
        await flushSettingsBestEffort()
        // Following a channel watches it, so unfollowing one stops watching it too.
        for (const edge of undo.follows) await unwatchOneChannel(edge.channelID)
      },
    },
    {
      name: 'likes',
      phase: 'Taking back likes',
      run: async () => {
        for (const like of undo.likes) {
          await deleteEndorsement(hex, 'like', like)
        }
        // This identity's pins on their things: kept, and no longer counted. The pin
        // reconciler is what holds them off from here on, and puts them back on unblock.
        const manifests = useFeedStore.getState().manifests
        for (const pin of usePinStore.getState().pinned) {
          const item = endorsedItemFor(pin)
          if (!item) continue
          const author =
            item.comment?.actor ?? manifests[item.channelID]?.authorDidDht
          if (author === did) await deleteEndorsement(hex, 'pin', item)
        }
      },
    },
    ...undo.reposts.map((r, i) => ({
      name: `repost:${i}`,
      phase: 'Taking down reposts',
      run: async () => {
        await unrepostFromChannel(
          needsClient(ctx),
          channelOf(r.channelID),
          targetOf(r.repost),
        )
        // Withdrawn once no channel of this identity's carries it any more.
        const stillCarried = undo.reposts.some(
          (other, j) =>
            j > i &&
            other.repost.channelID === r.repost.channelID &&
            other.repost.publishedAt === r.repost.publishedAt,
        )
        if (!stillCarried) {
          await deleteEndorsement(hex, 'repost', {
            channelID: r.repost.channelID,
            publishedAt: r.repost.publishedAt,
            comment: r.repost.comment,
          })
        }
      },
    })),
    ...undo.members.map((channelID) => ({
      name: `member:${channelID}`,
      phase: 'Removing from your channels',
      run: async () => {
        await removeMember(channelID, did)
      },
    })),
    ...undo.left.map((left) => ({
      name: `left:${left.channelID}`,
      phase: 'Leaving their channels',
      run: async () => {
        await unwatchOneChannel(left.channelID)
        await requestAccess(
          hex,
          channelKeyFromBase64(left.channelKey),
          left.didDht,
          true,
        )
      },
    })),
  ])
}

export async function runUnblock(
  action: UnblockAction,
  ctx: BlockContext,
): Promise<void> {
  const { did, undo } = action.intent
  const done = action.ledger.done ?? []
  const hex = ctx.appKeyHex

  // Members removed and channels left are not put back here: a removal re-keyed the
  // channel and a leave was a withdrawal they acted on, so getting either back is an
  // invitation or a request — offered, never done on this identity's behalf.
  await steps(done, ctx, [
    {
      name: 'unblock',
      phase: 'Unblocking',
      run: async () => {
        await setModeration(hex, 'block', did, false)
      },
    },
    {
      name: 'follows',
      phase: 'Following again',
      run: async () => {
        const auth = useAuthStore.getState()
        if (undo.person) auth.addHandleFollow(did)
        for (const edge of undo.follows) auth.addFollow(edge)
        await flushSettingsBestEffort()
        for (const edge of undo.follows) {
          await watchOneChannel(edge.didDht, edge.channelID)
        }
      },
    },
    {
      name: 'likes',
      phase: 'Liking again',
      run: async () => {
        for (const like of undo.likes) {
          // Named by the rule every gesture uses, so a like put back is the one a click
          // would write.
          await writeEndorsement(
            hex,
            'like',
            like,
            await referenceAuthorFor(like.channelID),
          )
        }
      },
    },
    ...undo.reposts.map((r, i) => ({
      name: `repost:${i}`,
      phase: 'Reposting again',
      run: async () => {
        await repostInChannel(
          needsClient(ctx),
          channelOf(r.channelID),
          r.repost,
        )
        await writeEndorsement(
          hex,
          'repost',
          {
            channelID: r.repost.channelID,
            publishedAt: r.repost.publishedAt,
            contentHash: r.contentHash,
            comment: r.repost.comment,
          },
          // The rule RepostButton uses, never one derived from the target: two rules for one
          // endorsement would each read the other's record as stale and rewrite it forever.
          await referenceAuthorFor(r.repost.channelID),
        )
      },
    })),
  ])
}
