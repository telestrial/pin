import { useEffect, useState } from 'react'
import { buildPostURL, type PostPlace } from '../core/channels'
import type { FeedChannel } from '../core/feed'
import type { ChannelVisibility, ItemRef } from '../core/types'
import { useAuthStore } from '../stores/auth'
import { manifestsOnScreen, useFeedStore } from '../stores/feed'
import { useReadChannels } from '../stores/reading'
import { holdVisited } from '../stores/visited'
import type { PublishedComment } from './channelConversations'
import { readChannelSighting } from './sightings'
import { visitChannel } from './visit'

// Links to posts and to comments under them (`buildPostURL`): the copying, from a post's or
// comment's ⋯, and the opening, from a pasted link.

/** Whether a link may be made to something in a channel of this tier. A link carries the
 *  channel's key; on Public and Private anybody who can see the page already holds it (the
 *  author's directory publishes it), and on Secret the key IS the invitation. An unknown
 *  tier makes none. */
export function linkable(visibility: ChannelVisibility | undefined): boolean {
  return visibility === 'public' || visibility === 'private'
}

/** A channel's author and key, when this identity holds them and a link may be made to it:
 *  your own channel, one you read, or one the Curator recorded you looking at. */
export function useChannelAddress(
  channelID: string,
): { author: string; channelKey: string } | null {
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const appKeyHex = useAuthStore((s) => s.storedKeyHex)
  const own = useAuthStore((s) =>
    s.myChannels.find((c) => c.channelID === channelID),
  )
  const read = useReadChannels().find((c) => c.channelID === channelID)
  const manifest = useFeedStore((s) => manifestsOnScreen(s)[channelID])
  const [sighted, setSighted] = useState<{
    author: string
    channelKey: string
    visibility?: ChannelVisibility
  } | null>(null)

  const held = !!own || !!(read?.channelKey && read.didDht)
  useEffect(() => {
    setSighted(null)
    if (held || !appKeyHex) return
    let cancelled = false
    void readChannelSighting(appKeyHex, channelID).then((s) => {
      if (!cancelled && s) setSighted(s)
    })
    return () => {
      cancelled = true
    }
  }, [held, appKeyHex, channelID])

  if (own) {
    return myDidDht && linkable(own.visibility)
      ? { author: myDidDht, channelKey: own.channelKey }
      : null
  }
  if (read?.channelKey && read.didDht) {
    return linkable(manifest?.visibility)
      ? { author: read.didDht, channelKey: read.channelKey }
      : null
  }
  return sighted && linkable(sighted.visibility)
    ? { author: sighted.author, channelKey: sighted.channelKey }
    : null
}

/** The link to a post or comment in `channelID`, or null when none may be made. */
export function usePostLink(
  channelID: string,
  place: PostPlace,
): string | null {
  const address = useChannelAddress(channelID)
  return address
    ? buildPostURL(address.author, address.channelKey, place)
    : null
}

/** Where a post link leads, once its channel is read. */
export type LinkTarget =
  /** The post; `missing` when the link named a comment under it that is not there. */
  | { kind: 'post'; item: ItemRef; channel: FeedChannel; missing?: 'comment' }
  | {
      kind: 'comment'
      item: ItemRef
      channel: FeedChannel
      comment: PublishedComment
    }
  /** The post (or the comment under it) is not there: the page that is, and what is
   *  missing. A channel that could not be read at all lands here too, and its page says
   *  why. */
  | { kind: 'channel'; channel: FeedChannel; missing?: 'post' }

/** Read the channel a post link names, as a page landing on it reads it, and find what the
 *  link points at. */
export async function resolvePostLink(link: {
  didDht: string
  channelID: string
  channelKey: string
  place: PostPlace
}): Promise<LinkTarget> {
  const visit = await visitChannel(link.channelKey, link.didDht)
  const channel: FeedChannel = {
    authorHandle: '',
    authorDidDht: link.didDht,
    channelID: link.channelID,
    name: visit.kind === 'read' ? visit.manifest.name : '',
  }
  if (visit.kind !== 'read') return { kind: 'channel', channel }
  // What the page that opens next shows of its counts and comments.
  holdVisited(link.channelID, {
    tallies: visit.tallies,
    conversations: visit.conversations,
  })

  const item = visit.manifest.items.find(
    (i) => i.publishedAt === link.place.publishedAt,
  )
  if (!item) return { kind: 'channel', channel, missing: 'post' }
  const wanted = link.place.comment
  if (!wanted) return { kind: 'post', item, channel }

  // Every conversation in the channel, the post's and every reply thread's: a comment is
  // found by its own address, wherever it sits.
  const comment = Object.values(visit.conversations ?? {})
    .flatMap((c) => c.comments)
    .find((c) => c.actor === wanted.actor && c.createdAt === wanted.createdAt)
  return comment
    ? { kind: 'comment', item, channel, comment }
    : { kind: 'post', item, channel, missing: 'comment' }
}
