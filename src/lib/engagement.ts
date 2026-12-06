// The endorsements this identity has made, as records in the doc.
//
// One signed record per endorsement, which the Curator's identity loop folds into the
// public directory. So this file writes; publishing is somebody else's job, and reading
// somebody ELSE's endorsements is the crawl's.
//
// PLAINTEXT, unlike a pin record. A pin is private — its record names a Sia object by
// share URL, and a share URL's fragment is that object's decryption key — where an
// endorsement exists in order to be published. Sealing something on its way to a public
// blob would protect nothing and cost the fold a decrypt. The same reasoning makes
// instance registrations plaintext.
//
// What keeps that safe at every visibility tier is that the subject is a HASH: a record
// for an unlisted channel carries no reference, so it is a countable token that reveals
// neither which channel it concerns nor that the channel exists. Only a holder of K can
// compute the subject and match it.
//
// Written where the deciding is, in the same shape as a pin record and for the same
// reason: an action knows exactly what it did, where something watching a list change
// afterwards has to work it out, and can never tell an absence from an endorsement
// another device made that hasn't arrived yet.

import {
  endorse_collection,
  endorse_comment_rkey,
  endorse_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { call, type GestureOn } from './api'
import { getRecord, listRecords, openDocs } from './docs'

/** The gestures that produce an endorsement.
 *
 *  Open on the wire — a reader folds the kinds it understands and ignores the rest — but
 *  a closed union here, because these are the ones this app can currently make.
 *
 *  All three are ACTOR-keyed, which is what each count means. A repost is one endorsement
 *  however many of your channels carry the post: the number is reposters rather than
 *  reposts, the same way a like is likers. Which of your own channels carry it is a
 *  different question, and one only you can answer. */
export type EndorsementKind = 'like' | 'pin' | 'repost'

/** What an endorsement is about, from the caller's side. `contentHash` is the version it
 *  is made against; the subject itself survives an edit, so this is what records that the
 *  wording has moved since. */
export type EndorsedItem = {
  channelID: string
  publishedAt: string
  contentHash?: string
  // Set to endorse a COMMENT on that post rather than the post. A comment's subject is
  // derived from who wrote it and when, not from the post's coordinates — so this replaces
  // the derivation instead of narrowing it, which is why it carries the pair it needs.
  //
  // channelID stays because it is what the CACHE is keyed by: a comment's counts sit beside
  // its post's in the same channel's doc.
  comment?: { actor: string; createdAt: string }
  // A comment withheld by its host, by its own address: all a placeholder publishes of
  // it. Stands in for `comment` where only the address is known, to reach its replies.
  withheld?: string
  // Set to endorse one ATTACHMENT of that post rather than the post, named by its content
  // hash. Its count is separate on purpose: keeping a file alive is not keeping the post
  // alive, so a partial custodian must not be counted as a full one.
  attachment?: string
}

export async function collection(): Promise<string> {
  await ensureWasm()
  return endorse_collection()
}

/** Where one endorsement lives. From Rust: the Curator's fold reads these records back,
 *  so the address can't be spelled twice. */
export async function endorsementRkey(
  kind: EndorsementKind,
  item: EndorsedItem,
): Promise<string> {
  await ensureWasm()
  if (item.comment) {
    return endorse_comment_rkey(
      kind,
      item.comment.actor,
      item.comment.createdAt,
    )
  }
  return endorse_rkey(kind, item.channelID, item.publishedAt, item.attachment)
}

/** When this identity's own endorsement of an item was made, or null when it holds none.
 *
 *  Presence and time in one read, because a row wants both: whether to fill the gesture,
 *  and whether the author's published count can have seen it yet. A record that won't
 *  parse reads as absent, the same as everywhere else here. */
export async function heldEndorsedAt(
  kind: EndorsementKind,
  item: EndorsedItem,
): Promise<string | null> {
  const [coll, rkey] = await Promise.all([
    collection(),
    endorsementRkey(kind, item),
  ])
  const held = decodeHeld(await getRecord(coll, rkey))
  if (!held) return null
  return typeof held.createdAt === 'string' ? held.createdAt : ''
}

/** A stored record, or null when there is none or it won't parse. Unreadable counts as
 *  absent: better to rewrite a record we can't verify than to leave one we can't account
 *  for in a count. */
function decodeHeld(
  stored: Uint8Array | undefined,
  // biome-ignore lint/suspicious/noExplicitAny: a stored record is untrusted JSON
): any | null {
  if (!stored) return null
  try {
    return JSON.parse(new TextDecoder().decode(stored))
  } catch {
    return null
  }
}

/** Like an item, or take the like back: a command to the Curator, which signs and writes
 *  the record (or deletes it) and asks delivery, the directory and the fold to run now. The
 *  rules are the Curator's (`pin_curator::api`, `like`): nothing is written when the held
 *  like already says the same, a rewrite keeps when it was first made, and the reference
 *  names the channel's author only for a public post. Answers whether a record was
 *  written or deleted. */
export async function setLike(
  appKeyHex: string,
  item: EndorsedItem,
  on: boolean,
): Promise<boolean> {
  await openDocs(appKeyHex)
  const target: GestureOn = {
    channelID: item.channelID,
    publishedAt: item.publishedAt,
    ...(item.comment ? { comment: item.comment } : {}),
    ...(item.attachment ? { attachment: item.attachment } : {}),
  }
  const answer = await call(
    on
      ? { verb: 'like', on: target, version: item.contentHash ?? '' }
      : { verb: 'unlike', on: target },
  )
  if (answer.error) throw new Error(answer.error.message)
  return on ? answer.ok === true : true
}

/** The rkeys of every endorsement recorded in the doc, so a caller can tell what this
 *  identity has already asserted without opening each record. */
export async function listEndorsementRkeys(
  appKeyHex: string,
): Promise<string[]> {
  await openDocs(appKeyHex)
  return listRecords(await collection())
}
