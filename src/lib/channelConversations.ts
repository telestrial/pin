// What a channel's readers said, as reached from a screen.
//
// The same two rungs a count takes and read the same way. The fast one is a live-synced
// copy of the author's own fold, which lands in the channel's own iroh-docs replica; the
// durable one is a per-channel map on Sia behind a DHT resolve and a download, which
// everyone holding K can reach and nobody wants to walk per row. So the Curator's loops
// land both at one address in this identity's own doc and a screen reads that.
//
// Apart from the counts, and deliberately: a feed row wants a number, where the words are
// wanted only when a post is opened. Merging them would make every row in a feed carry
// every comment body in it.

import {
  comment_subject,
  engagement_subject,
  thread_collection,
  thread_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { channelKeyFromBase64 } from '../core/crypto'
import type { ChannelManifest, Facet } from '../core/types'
import { ensureWasm } from '../core/wasm'
import { useVisitedStore } from '../stores/visited'
import {
  fetchConversations,
  resolveConversationsUrl,
} from './channelLocatorNative'
import type { CommentAttachment } from './comments'
import { getRecord, openDocs, putRecord } from './docs'
import type { EndorsedItem } from './engagement'

/** One comment, as its author signed it.
 *
 *  Verbatim, so a reader checks the signature against the actor's own key rather than
 *  trusting whoever published the page it appears on — which is what makes the words
 *  attributable to the person who wrote them instead of to the host displaying them. */
export type PublishedComment = {
  kind: string
  actor: string
  subject: string
  version: string
  createdAt: string
  sig: string
  body?: string
  // Where the same words sit as a Sia object of the commenter's own. A custody handle and
  // never the read path: the body above is what renders. Absent on a comment whose author
  // has not run a Curator, which is why keeping one is offered conditionally.
  bodyURL?: string
  // Files the commenter carries, in their own scope rather than the host's. So these can go
  // stale where the words cannot — a repack on the commenter's side rewrites every URL here
  // until the host crawls them again, and a comment degrades as words intact, media broken.
  attachments?: CommentAttachment[]
  // Annotations over the body: today, who it mentions. Signed, so what a reader resolves is
  // what the commenter picked — a mention is only a mention by virtue of the DID.
  facets?: Facet[]
}

/** A comment the host holds and has chosen not to publish, standing in its place so what
 *  was said back to it can still be reached. Its own address and when it was made, and
 *  nothing about who wrote it or what it said. The Curator's `WithheldComment`, verbatim. */
export type WithheldComment = {
  id: string
  createdAt: string
}

/** What a thread hands over: a comment, or the placeholder for one its host withheld. */
export type ThreadEntry = PublishedComment | WithheldComment

/** Whether what a thread hands over is a placeholder rather than a comment. */
export function isWithheld(c: ThreadEntry): c is WithheldComment {
  return !('actor' in c)
}

/** One subject's published conversation, newest first, with the placeholders for what the
 *  host withheld. The Curator's `Conversation`, verbatim. */
export type Conversation = {
  comments: PublishedComment[]
  updatedAt: string
  withheld: WithheldComment[]
}

/** A published conversation with this identity's own comments on the same subject that it
 *  does not carry yet, newest first: your own words show the moment you write them, and
 *  the host's copy takes over once it publishes them. Matched by signature, which names one
 *  record exactly. Null only when there is nothing to show at all.
 *
 *  And without what `me` took back: a comment by `me` that the host still publishes and
 *  `me` holds no record of is one withdrawn, here or on another device, and the host's copy
 *  is only what was last read of it. `me` is null when holding no record says nothing —
 *  before the doc is restored, its own records are not back yet. */
export function withOwnComments(
  published: Conversation | null,
  own: PublishedComment[],
  me: string | null,
): Conversation | null {
  const held = new Set(own.map((c) => c.sig))
  const kept =
    published && me !== null
      ? published.comments.filter((c) => c.actor !== me || held.has(c.sig))
      : (published?.comments ?? [])
  const carried = new Set(kept.map((c) => c.sig))
  const missing = own.filter((c) => !carried.has(c.sig))
  if (missing.length === 0 && kept.length === (published?.comments.length ?? 0))
    return published
  return {
    comments: [...kept, ...missing].sort((a, b) =>
      b.createdAt.localeCompare(a.createdAt),
    ),
    updatedAt: published?.updatedAt ?? '',
    withheld: published?.withheld ?? [],
  }
}

/** The subject an item's conversation is filed under: what its comments are addressed
 *  at. */
export async function threadSubject(item: EndorsedItem): Promise<string> {
  await ensureWasm()
  // A comment's own conversation is its replies, addressed by the comment — by the address
  // a placeholder carries when that is all that was published of it.
  return (
    item.withheld ??
    (item.comment
      ? comment_subject(item.comment.actor, item.comment.createdAt)
      : engagement_subject(item.channelID, item.publishedAt, item.attachment))
  )
}

async function threadAddress(item: EndorsedItem): Promise<[string, string]> {
  return [
    thread_collection(),
    thread_rkey(item.channelID, await threadSubject(item)),
  ]
}

/** An item's conversation as this identity currently holds it, or null when nothing is
 *  cached — which is ordinary and means the same as none: nobody has commented, or no pass
 *  has read this channel's conversations yet. */
export async function readConversation(
  appKeyHex: string,
  item: EndorsedItem,
): Promise<Conversation | null> {
  try {
    await openDocs(appKeyHex)
    const [collection, rkey] = await threadAddress(item)
    const stored = await getRecord(collection, rkey)
    if (!stored) {
      // A channel only looked at has its conversations with the page that read it.
      const visited = useVisitedStore.getState().channels[item.channelID]
      if (visited) {
        return visited.conversations?.[await threadSubject(item)] ?? null
      }
      console.debug(`no conversation held at ${collection}/${rkey}`)
      return null
    }
    return JSON.parse(new TextDecoder().decode(stored)) as Conversation
  } catch (e) {
    // A cache that won't open or won't parse reads as no comments, which is what a post
    // with none shows anyway. Nothing about a conversation is worth failing a render over.
    console.warn('could not read a conversation:', e)
    return null
  }
}

/** Read one channel's published conversations and cache them, for a channel no pass has
 *  covered yet — a just-pasted subscribe URL, or a tab whose loop hasn't come round.
 *
 *  The fall-through rung, and the counterpart of warming a channel's counts. Best-effort
 *  and unawaited by its caller: a channel with no published conversations is the common
 *  case rather than a failure, and its manifest says so, so it costs no lookup. */
export async function warmChannelConversations(
  appKeyHex: string,
  channelID: string,
  channelKeyB64: string,
  author: string,
  manifest: Pick<ChannelManifest, 'conversations'>,
): Promise<void> {
  if (!manifest.conversations) return
  try {
    const k = channelKeyFromBase64(channelKeyB64)
    // A held URL warms nothing: what it names is what was read before, and caching it would
    // put an older read in as current.
    const at = await resolveConversationsUrl(k, author)
    if (!at || at.held) return
    const itemURL = at.url

    const map = JSON.parse(
      await fetchConversations(k, author, itemURL),
    ) as Record<string, Conversation>
    await openDocs(appKeyHex)
    await ensureWasm()
    const collection = thread_collection()
    const encoder = new TextEncoder()
    for (const [subject, conversation] of Object.entries(map)) {
      await putRecord(
        collection,
        thread_rkey(channelID, subject),
        encoder.encode(JSON.stringify(conversation)),
      )
    }
  } catch {
    // The Curator's loops cover this channel on their own cadence, so a failure here costs
    // a pass rather than the words.
  }
}
