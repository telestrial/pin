// Comments as this identity holds them, and the shapes a comment is named in.
//
// Writing one is a Curator command (`comment`, see `CommentThread`): its words and files go
// up, then the Curator signs and writes the record — sealed, and naming whose post it is, as
// what it knows of the channel says. Everything after the record is the Curator's too:
// publishing the blob a crawl reads, knocking it through to the author, and being told when
// it goes. Whether the author has taken it in is a question about THEIR surface, answered by
// reading what they publish.

import {
  comment_collection,
  comment_rkey,
  max_comment_attachments,
  max_comment_bytes,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { ItemType } from '../core/types'
import { ensureWasm } from '../core/wasm'
import type { PinInput } from '../stores/pin'
import { type CommentOn, call } from './api'
import type { PublishedComment } from './channelConversations'
import { getRecord, listRecords, openDocs } from './docs'
import type { EndorsedItem } from './engagement'
import { LIBRARY_CHANNEL } from './pinUpload'
import { rememberWithdrawn } from './withdrawn'

/** The longest body a comment may carry, in bytes.
 *
 *  From Rust, because it is the limit the RECEIVER applies: a host refuses a body over it,
 *  so a composer that allowed more would produce records nobody would take. Bytes rather
 *  than characters for the same reason it is bytes there — bytes are what get allocated. */
export async function maxCommentBytes(): Promise<number> {
  await ensureWasm()
  return max_comment_bytes()
}

/** How many files a comment may carry.
 *
 *  From Rust for the same reason the byte limit is: the host refuses a record over it, so a
 *  composer that let somebody pick one more would fail them at the signature, having already
 *  uploaded the file. */
export async function maxCommentAttachments(): Promise<number> {
  await ensureWasm()
  return max_comment_attachments()
}

/** Where in a comment's body a facet applies. UTF-8 BYTE offsets, matching how the body is
 *  measured everywhere else — a post's facets use the same convention. */
export type FacetIndex = { byteStart: number; byteEnd: number }

/** A mention inside a comment, anchored by DID.
 *
 *  Mirrors `pin_engagement::Facet`, and the field names are the contract: this is handed to
 *  Rust as JSON and parsed into that type, so a rename on either side is a runtime parse
 *  failure and nothing before it.
 *
 *  Byte-identical in shape to a post's facet, deliberately — a comment is post-shaped to a
 *  reader, so whatever renders a mention should not have to ask which it is looking at. */
export type CommentFacet = {
  index: FacetIndex
  features: { $type: string; did: string; handle?: string }[]
}

/** A file a comment carries, already uploaded.
 *
 *  Mirrors `pin_engagement::CommentAttachment`, and the field names are the contract — this
 *  is handed to Rust as JSON and parsed into that type, so a rename on either side is a
 *  parse failure rather than a compile error.
 *
 *  The bytes stay in the commenter's own Sia scope: a host publishes a comment's words and
 *  not its files, because words are bounded and a file is whatever the sender picked. So a
 *  reader fetches these from wherever the commenter put them, and they live exactly as long
 *  as the commenter goes on paying for them. */
export type CommentAttachment = {
  url: string
  mimeType: string
  filename?: string
  byteSize: number
  contentHash: string
}

/** How many bytes a body would take, so a composer can count down honestly. */
export function bodyBytes(body: string): number {
  return new TextEncoder().encode(body).length
}

/** One comment this identity has written, as it sits in the doc. */
export type HeldComment = {
  commentID: string
  createdAt: string
  body: string
}

async function collection(): Promise<string> {
  await ensureWasm()
  return comment_collection()
}

/** Take one comment back.
 *
 *  Deleting the record is the whole of it; the Curator's delivery tells whoever it reached.
 *  Remembered first, as a withdrawn gesture is: on web the deletion is durable only once the
 *  snapshot catches up, and the boot restore would otherwise put the comment back (see
 *  `lib/withdrawn`). */
export async function withdrawComment(
  appKeyHex: string,
  item: EndorsedItem,
  commentID: string,
): Promise<void> {
  await ensureWasm()
  await openDocs(appKeyHex)
  const rkey = comment_rkey(await subjectFor(item), commentID)
  rememberWithdrawn(await collection(), rkey)
  const answer = await call({
    verb: 'withdraw-comment',
    on: commentOn(item),
    commentID,
  })
  if (answer.error) throw new Error(answer.error.message)
}

/** What a comment on `item` is said on, as a command names it. */
export function commentOn(item: EndorsedItem): CommentOn {
  return {
    channelID: item.channelID,
    publishedAt: item.publishedAt,
    ...(item.comment
      ? {
          comment: {
            actor: item.comment.actor,
            createdAt: item.comment.createdAt,
          },
        }
      : {}),
  }
}

/** Every comment this identity holds on `subject`, as it signed them.
 *
 *  What a screen shows of your own comments before their host has published them: the
 *  record is in the doc the moment the comment is made, where the host's conversation
 *  arrives once it has taken the comment in. */
export async function ownCommentsOn(
  subject: string,
): Promise<PublishedComment[]> {
  const coll = await collection()
  const out: PublishedComment[] = []
  for (const rkey of await listRecords(coll)) {
    if (!rkey.startsWith(`${subject}:`)) continue
    const bytes = await getRecord(coll, rkey)
    if (!bytes) continue
    try {
      out.push(JSON.parse(new TextDecoder().decode(bytes)) as PublishedComment)
    } catch {
      // A record that will not parse is one fewer comment shown, nothing more.
    }
  }
  return out
}

/** Whether this identity still holds the comment it wrote at one address.
 *
 *  What a row needs to offer taking it back: the published conversation says what the HOST
 *  is showing, which is a different question from what this identity still stands behind. */
export async function holdsComment(
  item: EndorsedItem,
  commentID: string,
): Promise<boolean> {
  await ensureWasm()
  const held = await getRecord(
    await collection(),
    comment_rkey(await subjectFor(item), commentID),
  )
  return held !== null && held !== undefined
}

/** What keeping one comment pins, or null when there is nothing to keep.
 *
 *  Null until the comment's author has minted its body object — a comment written by
 *  somebody whose Curator has not run yet reads fine and offers no custody, because there
 *  is no address to take custody of.
 *
 *  Stored as a LIBRARY pin, which is what a kept comment is: bytes in your scope that were
 *  never published to a channel of yours. `origin` is what makes it more than loose bytes —
 *  it names the post the comment sits under, which locates the channel doc its counts live
 *  in, and the comment itself, which is what those counts are about.
 *
 *  `version` is the comment's signature. The signature covers the body, so it changes when
 *  the wording does and is stable otherwise, which is exactly what an endorsement's version
 *  records — and a comment carries no separate content hash to use instead. */
export function pinInputForComment(
  comment: Pick<
    PublishedComment,
    'actor' | 'createdAt' | 'body' | 'bodyURL' | 'sig'
  >,
  post: { channelID: string; publishedAt: string },
): PinInput | null {
  if (!comment.bodyURL || !comment.body) return null
  return {
    item: {
      // Never read for a pin: `pinItem` works off the share URL, and the object id comes
      // back from Sia. Empty is what every other synthesized ref here uses.
      id: '',
      itemURL: comment.bodyURL,
      type: 'text',
      title: '',
      summary: comment.body,
      // The comment's own time, so a kept comment sorts where it was said.
      publishedAt: comment.createdAt,
      mimeType: 'text/plain',
      byteSize: bodyBytes(comment.body),
      contentHash: comment.sig,
    },
    channel: LIBRARY_CHANNEL,
    origin: {
      channelID: post.channelID,
      publishedAt: post.publishedAt,
      commentActor: comment.actor,
      commentCreatedAt: comment.createdAt,
    },
  }
}

/** What keeping one FILE of a comment pins.
 *
 *  The escape hatch the attachment design names: a comment's files stay in its author's own
 *  Sia scope and last exactly as long as they go on paying for them, so anyone who wants one
 *  to outlive that takes custody of it with the gesture that already means custody. It is
 *  also what pin-on-a-comment means for a host, whose channel already publishes the words —
 *  the media is the only part with custody left at stake.
 *
 *  Mirrors the existing object rather than uploading: the bytes are already on Sia, so this
 *  is a second custodian for them and not a second copy.
 *
 *  `origin` names the comment AND the file, and the second half is load-bearing: without it
 *  this would be indistinguishable from keeping the comment, and the endorsement published
 *  for one would claim the other. See `endorsedItemFor`. */
export function pinInputForCommentFile(
  file: CommentAttachment,
  comment: Pick<PublishedComment, 'actor' | 'createdAt'>,
  post: { channelID: string; publishedAt: string },
): PinInput {
  return {
    item: {
      // A comment's file carries no object id — that id names an object in the COMMENTER's
      // scope, which is no use to anyone else — so the share URL is what keys the bytes, the
      // same fallback a legacy post attachment takes.
      id: file.url,
      itemURL: file.url,
      type: itemTypeForMime(file.mimeType),
      title: file.filename ?? '',
      // Stamped now: this is a copy made at this moment, and nothing else in the record says
      // what it is a copy of.
      publishedAt: new Date().toISOString(),
      mimeType: file.mimeType,
      byteSize: file.byteSize,
      // For a file the identity and the version are one hash: change the bytes and it is a
      // different file, so there is no drift to record separately.
      contentHash: file.contentHash,
      filename: file.filename,
    },
    channel: LIBRARY_CHANNEL,
    origin: {
      channelID: post.channelID,
      publishedAt: post.publishedAt,
      commentActor: comment.actor,
      commentCreatedAt: comment.createdAt,
      commentFileHash: file.contentHash,
    },
  }
}

/** What kind of library item a file reads as. Same mapping the post-attachment path uses;
 *  duplicated rather than shared because `filePin` speaks `AttachmentRef` and this speaks
 *  the comment's own shape, and three lines beat a type both sides have to satisfy. */
function itemTypeForMime(mimeType: string): ItemType {
  if (mimeType.startsWith('image/')) return 'image'
  if (mimeType.startsWith('audio/')) return 'audio'
  if (mimeType.startsWith('video/')) return 'video'
  if (mimeType === 'text/html') return 'app'
  return 'file'
}

/** The subject a comment on this thing is addressed at.
 *
 *  One derivation for every caller that has to find a comment again — taking it back,
 *  asking whether we still hold it — so a reply cannot be written at one address and looked
 *  for at another. That class of bug is why the write path reads its subject off the signed
 *  record rather than recomputing it. */
async function subjectFor(item: EndorsedItem): Promise<string> {
  const { comment_subject, engagement_subject } = await import(
    '../../crates/pin-core/pkg/pin_core.js'
  )
  return item.comment
    ? comment_subject(item.comment.actor, item.comment.createdAt)
    : engagement_subject(item.channelID, item.publishedAt, item.attachment)
}
