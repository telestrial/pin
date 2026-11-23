// Blocking somebody, and lifting the block, as the journal runs them.
//
// Drives the handlers themselves, the way the comment tests drive theirs: the path under
// test is intent → what changes, and a mounted runner would add a poll to every assertion
// without covering a step. The Curator's half — the block record, a member's removal, a
// leave — is recorded rather than run, the Curator's engine not running under jsdom; its
// binding is the sync tier's to cover.

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)
const curator = vi.hoisted(() => ({
  blocked: [] as { did: string; undo: unknown }[],
  unblocked: [] as string[],
  removed: [] as { channelID: string; did: string }[],
  left: [] as { author: string; withdrawn: boolean }[],
}))
vi.mock('../lib/moderation', () => ({
  blockPerson: async (_hex: string, did: string, undo: unknown) => {
    curator.blocked.push({ did, undo })
    return true
  },
  setModeration: async (
    _hex: string,
    list: string,
    id: string,
    on: boolean,
  ) => {
    if (list === 'block' && !on) curator.unblocked.push(id)
    return true
  },
}))
vi.mock('../lib/members', () => ({
  removeMember: async (channelID: string, did: string) => {
    curator.removed.push({ channelID, did })
    return 1
  },
}))
vi.mock('../lib/access', () => ({
  requestAccess: async (
    _hex: string,
    _key: Uint8Array,
    author: string,
    withdrawn: boolean,
  ) => {
    curator.left.push({ author, withdrawn })
    return {}
  },
}))

import type { Undo } from '../core/moderation'
import type { RepostRef } from '../core/types'
import { type BlockContext, runBlock, runUnblock } from '../lib/actions/block'
import { command } from '../lib/api'
import { undoFor } from '../lib/blockUndo'
import { resolveChannelViaLocator } from '../lib/channelLocator'
import { endorsementRkey, writeEndorsement } from '../lib/engagement'
import type { BlockAction, UnblockAction } from '../stores/actionQueue'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { usePinStore } from '../stores/pin'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  circulateInChannel,
  createFakeApp,
  heldSettings,
  mountAs,
  pendingWork,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const POSTED = '2026-10-01T00:00:00.000Z'

describe('integration: blocking and unblocking', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    curator.blocked.length = 0
    curator.unblocked.length = 0
    curator.removed.length = 0
    curator.left.length = 0
  })

  it('takes away what it records, does nothing twice on a resume, and puts it back', async () => {
    const app = createFakeApp()
    const me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
    const dave = app.createAccount({ did: 'did:plc:dave', handle: 'dave.test' })
    const daves = await authorCreateChannel(dave, { name: 'Dave’s' })
    const mine = await authorCreateChannel(me, { name: 'Mine' })
    mountAs(me, {
      myChannels: [{ ...mine, name: 'Mine' }],
      subscriptions: [
        {
          authorHandle: '',
          didDht: dave.didDht,
          channelID: daves.channelID,
          channelKey: daves.channelKey,
          addedAt: POSTED,
        } as never,
      ],
    })
    // Followed as the Curator holds it, and as the screen the block was pressed on saw it.
    await restoredAs(me)
    await command({
      verb: 'record-own-channel',
      channelKey: mine.channelKey,
      name: 'Mine',
      visibility: 'public',
      showOnProfile: true,
    })
    await command({ verb: 'follow-person', did: dave.didDht })
    await command({
      verb: 'follow-channel',
      author: dave.didDht,
      channelID: daves.channelID,
    })
    useAuthStore.setState({
      handleFollows: [dave.didDht],
      follows: [{ didDht: dave.didDht, channelID: daves.channelID }],
    })
    const hex = me.appKeyHex
    const post = {
      channelID: daves.channelID,
      publishedAt: POSTED,
      contentHash: 'bafkreidave',
    }
    await writeEndorsement(hex, 'like', post, dave.didDht)
    const repost: RepostRef = {
      didDht: dave.didDht,
      channelID: daves.channelID,
      publishedAt: POSTED,
      repostedAt: POSTED,
    }
    const withRepost = await circulateInChannel(me, mine, repost)
    // A post of his this identity keeps, and the pin record that counts it.
    const davesManifest = await resolveChannelViaLocator(
      daves.channelKey,
      dave.didDht,
    )
    if (!davesManifest) throw new Error('his channel did not resolve')
    useFeedStore.setState({
      manifests: {
        [mine.channelID]: withRepost,
        // As a real manifest names its author; the fake's create leaves it out.
        [daves.channelID]: { ...davesManifest, authorDidDht: dave.didDht },
      },
    })
    usePinStore.setState({
      pinned: [
        {
          item: {
            id: 'obj1',
            itemURL: 'sia://obj1',
            type: 'text',
            title: '',
            summary: 'his',
            publishedAt: POSTED,
            mimeType: 'text/markdown',
            byteSize: 3,
            contentHash: 'bafkreidave',
          },
          channel: {
            authorHandle: '',
            channelID: daves.channelID,
            name: 'Dave’s',
          },
          objectID: 'obj1',
          pinnedAt: POSTED,
        },
      ],
    })
    await writeEndorsement(hex, 'pin', post, dave.didDht)
    const pinKey = `endorse/${await endorsementRkey('pin', post)}`

    const left = {
      channelID: daves.channelID,
      channelKey: daves.channelKey,
      didDht: dave.didDht,
      name: 'Dave’s',
    }
    const undo: Undo = await undoFor(hex, dave.didDht, {
      members: [mine.channelID],
      left: [left],
    })
    expect(undo).toMatchObject({
      person: true,
      follows: [{ didDht: dave.didDht, channelID: daves.channelID }],
      likes: [
        {
          channelID: daves.channelID,
          publishedAt: POSTED,
          contentHash: 'bafkreidave',
        },
      ],
      reposts: [{ channelID: mine.channelID, repost }],
      members: [mine.channelID],
      left: [left],
    })

    const steps: string[] = []
    const ctx: BlockContext = {
      appKeyHex: hex,
      setPhase: () => {},
      markStep: (s) => steps.push(s),
    }
    const block: BlockAction = {
      id: 'b',
      kind: 'block',
      state: 'running',
      progress: 0,
      createdAt: POSTED,
      title: 'dave',
      successLabel: 'Blocked',
      failLabel: 'Block',
      intent: { did: dave.didDht, name: 'dave', at: POSTED, undo },
      ledger: {},
    }
    await runBlock(block, ctx)

    const likeKey = `endorse/${await endorsementRkey('like', post)}`
    // The repost is the Curator's to take down and put back (`pin_curator::pending`); what
    // the block owes is the command, and a later press replaces one still pending.
    const target = {
      didDht: dave.didDht,
      channelID: daves.channelID,
      publishedAt: POSTED,
    }
    expect(curator.blocked, 'the record first, with what it took').toEqual([
      { did: dave.didDht, undo },
    ])
    const blocked = await heldSettings()
    expect(blocked.followedPeople).toEqual([])
    // Only his: a public channel of this identity's own follows itself.
    expect(blocked.followedChannels.map((c) => c.channelID)).toEqual([
      mine.channelID,
    ])
    expect(docStore.has(likeKey), 'the like is taken back').toBe(false)
    expect(docStore.has(pinKey), 'the pin is no longer counted').toBe(false)
    expect(usePinStore.getState().pinned, 'and still kept').toHaveLength(1)
    expect(pendingWork(), 'the repost is taken down').toEqual([
      { verb: 'unrepost', channelID: mine.channelID, target },
    ])
    expect(curator.removed).toEqual([
      { channelID: mine.channelID, did: dave.didDht },
    ])
    expect(curator.left).toEqual([{ author: dave.didDht, withdrawn: true }])

    // A resume after everything landed does none of it again.
    await runBlock({ ...block, ledger: { done: steps } }, ctx)
    expect(curator.blocked).toHaveLength(1)
    expect(curator.removed).toHaveLength(1)
    expect(curator.left).toHaveLength(1)

    const unblock: UnblockAction = {
      ...block,
      kind: 'unblock',
      successLabel: 'Unblocked',
      failLabel: 'Unblock',
      intent: { did: dave.didDht, name: 'dave', undo },
      ledger: {},
    }
    await runUnblock(unblock, { ...ctx, markStep: () => {} })
    expect(curator.unblocked).toEqual([dave.didDht])
    const unblocked = await heldSettings()
    expect(unblocked.followedPeople.map((p) => p.did)).toEqual([dave.didDht])
    expect(unblocked.followedChannels).toContainEqual(
      expect.objectContaining({
        author: dave.didDht,
        channelID: daves.channelID,
      }),
    )
    expect(docStore.has(likeKey), 'the like is back').toBe(true)
    expect(
      JSON.parse(new TextDecoder().decode(docStore.get(likeKey))).version,
      'as the version it was',
    ).toBe('bafkreidave')
    expect(pendingWork(), 'the repost is back').toEqual([
      expect.objectContaining({
        verb: 'repost',
        channelID: mine.channelID,
        target,
      }),
    ])
    expect(
      curator.removed,
      'a removed member is offered back, never put back',
    ).toHaveLength(1)
  })
})
