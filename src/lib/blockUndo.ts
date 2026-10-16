// What blocking somebody would take away, worked out when the block is asked for.
//
// Frozen into the block action at that moment and written into the block record, so the
// unblock puts back exactly this. Only what has no single writer to rebuild it — the pin
// and follow endorsements are derived from the pins and follows held, and come back on
// their own.

import type { LeftChannel, Undo } from '../core/moderation'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { openDocs } from './docs'
import { collection, endorsementRkey } from './engagement'
import { readAll } from './records'

/** A held endorsement, as much of it as this reads. */
type Held = {
  kind: string
  version?: string
  ref?: {
    didDht: string
    channelID: string
    publishedAt?: string
    attachment?: string
  }
}

/** What blocking `did` takes away. `members` are the channels of this identity's to remove
 *  them from and `left` their channels to leave — both chosen by the person blocking.
 *
 *  A like is found by the reference it names, which only a like on something PUBLIC
 *  carries: a like on a members-only post, or on one of their comments, names a subject
 *  hash alone and cannot be told apart here, so it stays. */
export async function undoFor(
  appKeyHex: string,
  did: string,
  choice: { members: string[]; left: LeftChannel[] },
): Promise<Undo> {
  const auth = useAuthStore.getState()
  const manifests = useFeedStore.getState().manifests

  await openDocs(appKeyHex)
  const held = await readAll<Held>(await collection())
  const likes: Undo['likes'] = held.flatMap(([, r]) => {
    const ref = r.ref
    if (r.kind !== 'like' || ref?.didDht !== did || !ref.publishedAt) return []
    return [
      {
        channelID: ref.channelID,
        publishedAt: ref.publishedAt,
        contentHash: r.version,
        ...(ref.attachment ? { attachment: ref.attachment } : {}),
      },
    ]
  })

  const versions = new Map(held.map(([rkey, r]) => [rkey, r.version]))
  const reposts: Undo['reposts'] = []
  for (const owned of auth.myChannels) {
    for (const repost of manifests[owned.channelID]?.reposts ?? []) {
      if (repost.didDht !== did && repost.comment?.actor !== did) continue
      const rkey = await endorsementRkey('repost', {
        channelID: repost.channelID,
        publishedAt: repost.publishedAt,
        comment: repost.comment,
      })
      reposts.push({
        channelID: owned.channelID,
        repost,
        contentHash: versions.get(rkey),
      })
    }
  }

  return {
    person: auth.handleFollows.includes(did),
    follows: auth.follows.filter((f) => f.didDht === did),
    likes,
    reposts,
    members: choice.members,
    left: choice.left,
  }
}
