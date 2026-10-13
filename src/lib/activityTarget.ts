import type { CirculatedComment, FeedEntry } from '../core/feed'
import type { PortalOutcome, PortalTarget } from './repost'
import { channelOfSource } from './repost'

// Where pressing an Activity row goes when the row is about a comment: to that comment,
// opened on its own page under the post it was said on — the thing the row was, rather than
// the person who did it.

/** A post, by what locates it from anywhere: whose channel, which channel, when. */
export type PostCoords = {
  didDht: string
  channelID: string
  publishedAt: string
}

/** A comment as Activity holds it: the signed record, with the fields a page reads. */
export type CommentRecord = {
  actor: string
  createdAt: string
  sig: string
  body?: string
  bodyURL?: string
  attachments?: CirculatedComment['attachments']
  facets?: CirculatedComment['facets']
  post?: { didDht: string; channelID: string; publishedAt?: string }
  ref?: { didDht: string; channelID: string; publishedAt?: string }
}

/** Where a comment was said, from its record: the post it names, or failing that its
 *  reference — which only a top-level comment on a public post carries. Null for a record
 *  that names neither, which is a comment signed before comments named their post. */
export function postOf(record: CommentRecord): PostCoords | null {
  const at = record.post ?? record.ref
  if (!at?.didDht || !at.channelID || !at.publishedAt) return null
  return {
    didDht: at.didDht,
    channelID: at.channelID,
    publishedAt: at.publishedAt,
  }
}

/** A comment as a page shows it. */
export function circulated(record: CommentRecord): CirculatedComment {
  return {
    actor: record.actor,
    createdAt: record.createdAt,
    sig: record.sig,
    body: record.body,
    bodyURL: record.bodyURL,
    attachments: record.attachments,
    facets: record.facets,
  }
}

type Post = Pick<FeedEntry, 'item' | 'channel'>

/** The post at `at`: out of the feed when the feed holds it, which costs nothing, and
 *  otherwise resolved the way a repost resolves its source — through the author's
 *  directory, or straight from a key this identity already holds. Null when it cannot be
 *  read or is gone. */
export async function postAt(
  at: PostCoords,
  entries: readonly FeedEntry[],
  resolve: (target: PortalTarget) => Promise<PortalOutcome>,
): Promise<Post | null> {
  const held = entries.find(
    (e) =>
      !e.repost &&
      !e.comment &&
      e.channel.channelID === at.channelID &&
      e.item.publishedAt === at.publishedAt,
  )
  if (held) return { item: held.item, channel: held.channel }
  const outcome = await resolve(at)
  if (outcome.state !== 'resolved') return null
  return { item: outcome.item, channel: channelOfSource(outcome.source) }
}

/** The page for one comment on one post, as Home opens a feed row. */
export function commentEntry(post: Post, record: CommentRecord): FeedEntry {
  return { item: post.item, channel: post.channel, comment: circulated(record) }
}
