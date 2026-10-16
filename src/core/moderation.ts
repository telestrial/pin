// What a mute or block does to a feed entry. Pure, so every view that shows entries asks
// the same question the same way.

import type { FeedEntry } from './feed'

/** Who this identity has muted and blocked. Field names are the Curator's, verbatim. */
export type Moderation = {
  /** Blocked people, did:dht to when the block was made — null when this instance cannot
   *  read that yet, which is still a block. */
  blocked: Record<string, string | null>
  mutedPeople: string[]
  mutedChannels: string[]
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
