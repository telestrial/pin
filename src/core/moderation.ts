// What a mute or block does to a feed entry. Pure, so every view that shows entries asks
// the same question the same way.

import type { FeedEntry } from './feed'
import type { FollowEdge, RepostRef } from './types'

/** A like a block withdrew: what was liked, and the version liked — its content hash, which
 *  the like signs, so the one put back is the one taken. Mirrors
 *  `pin_curator::moderation::UndoneLike`. */
export type UndoneLike = {
  channelID: string
  publishedAt: string
  contentHash?: string
  attachment?: string
}

/** A repost a block took out: which of this identity's channels carried it, what, and the
 *  version its endorsement signed. */
export type UndoneRepost = {
  channelID: string
  repost: RepostRef
  contentHash?: string
}

/** One of their members-only channels a block left: enough to ask to join again. */
export type LeftChannel = {
  channelID: string
  channelKey: string
  didDht: string
  name: string
}

/** What a block took away, so lifting it can put that back. The Curator's `Undo`, which it
 *  works out when the block runs. Only what has no single writer to rebuild it: pin
 *  endorsements come back on their own. */
export type Undo = {
  person: boolean
  follows: FollowEdge[]
  likes: UndoneLike[]
  reposts: UndoneRepost[]
  /** Channels of this identity's they were removed from, to offer an invitation back. */
  members: string[]
  left: LeftChannel[]
}

/** A block, as the Curator holds it. Its `Block`, verbatim. */
export type Block = {
  at: string
  undo: Undo
}

/** Who this identity has muted and blocked. Field names are the Curator's, verbatim. */
export type Moderation = {
  /** Blocked people, did:dht to the block — null when this instance cannot read it yet,
   *  which is still a block. */
  blocked: Record<string, Block | null>
  mutedPeople: string[]
  mutedChannels: string[]
}

/** A block or unblock the Curator has accepted and not finished: what it needs here. */
export type PendingBlock = {
  verb: string
  did?: string
  at: string
}

/** The lists with this identity's pending blocks and unblocks applied, in the order they
 *  were made — your own acts are instant for you, ahead of the Curator writing the record.
 *  A pending block counts with nothing known of what it took (null) until it lands. */
export function withPending(
  m: Moderation,
  pending: readonly PendingBlock[],
): Moderation {
  const acts = pending
    .filter((p) => (p.verb === 'block' || p.verb === 'unblock') && p.did)
    .sort((a, b) => a.at.localeCompare(b.at))
  if (acts.length === 0) return m
  const blocked = { ...m.blocked }
  for (const p of acts) {
    const did = p.did as string
    if (p.verb === 'block') blocked[did] = blocked[did] ?? null
    else delete blocked[did]
  }
  return { ...m, blocked }
}

/** What to do with one entry:
 *  - `show` it;
 *  - `hide` it, because the voice it is in is muted or blocked — a list leaves it out;
 *  - or show a placeholder in its place, because somebody else circulated something by a
 *    person or channel this identity muted or blocked. A muted one can still be opened; a
 *    blocked one cannot. */
export type EntryVerdict = 'show' | 'hide' | 'muted' | 'blocked'

/** Whether a person is muted or blocked. Blocked outranks muted: a block is a mute and more. */
export function personVerdict(
  did: string | undefined,
  m: Moderation,
): 'muted' | 'blocked' | null {
  if (!did) return null
  if (did in m.blocked) return 'blocked'
  if (m.mutedPeople.includes(did)) return 'muted'
  return null
}

export function entryVerdict(
  entry: FeedEntry,
  m: Moderation | null,
): EntryVerdict {
  if (!m) return 'show'
  if (entry.repost) {
    // A muted channel's reposts are in its voice, and so are a muted person's.
    const by = entry.repost.channel
    if (
      m.mutedChannels.includes(by.channelID) ||
      personVerdict(by.authorDidDht, m)
    )
      return 'hide'
    // What was circulated: a comment is its author's, a post is its channel's.
    const source = entry.comment
      ? personVerdict(entry.comment.actor, m)
      : (personVerdict(entry.channel.authorDidDht, m) ??
        (m.mutedChannels.includes(entry.channel.channelID) ? 'muted' : null))
    return source ?? 'show'
  }
  if (
    m.mutedChannels.includes(entry.channel.channelID) ||
    personVerdict(entry.channel.authorDidDht, m)
  )
    return 'hide'
  return 'show'
}
