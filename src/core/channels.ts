import {
  manifest_append_item,
  manifest_build_item,
  manifest_delete_item,
  manifest_edit_item,
} from '../../crates/pin-core/pkg/pin_core.js'
import { channelKeyFromBase64, deriveChannelID } from './crypto'
import type {
  AttachmentRef,
  ChannelManifest,
  Facet,
  ItemRef,
  ItemType,
  OwnedChannel,
} from './types'
import { ensureWasm } from './wasm'

export type AttachmentSource =
  | {
      kind: 'url'
      url: string
      mimeType: string
      filename?: string
      byteSize: number
      // Carried through from the source ItemRef when re-attaching an
      // already-uploaded library item; lets the resulting AttachmentRef
      // keep a stable cache key and a known objectID even though we
      // never re-fetch the bytes.
      contentHash?: string
      objectID?: string
    }
  | { kind: 'bytes'; bytes: Uint8Array; mimeType: string; filename: string }

export type ItemPayload = {
  type: ItemType
  title: string
  summary?: string
  mimeType: string
  bytes: Uint8Array
  durationMs?: number
  filename?: string
  attachments?: AttachmentRef[]
  attachmentSources?: AttachmentSource[]
  // Mention (and future pin.itemLink) annotations over the body. Carried onto
  // the ItemRef by buildItemRef; the edit path preserves them via the passed ref.
  facets?: Facet[]
}

// --- manifest transforms -------------------------------------------------------
//
// Bindings now, not implementations. The rules for changing a channel live in
// `pin_manifest` and are reached through pin-core, because the Curator applies the
// same rules when it publishes or repacks with no UI open — and because these are what
// decide which bytes get DELETED, so two implementations disagreeing wouldn't be
// untidy, it would drop bytes something still points at.
//
// Each hands the clock across explicitly: SystemTime::now() panics on wasm32, and the
// timestamp has to be the one JavaScript would have written, since a manifest's
// publishedAt is compared as a string to tell a newer copy from an older one.
//
// Manifests cross as JSON — the shape they already travel in everywhere else (sealed
// under K on Sia, cached in the doc), so nothing here invents a second encoding.

const stamp = () => new Date().toISOString()
const idList = (set: ReadonlySet<string>) => [...set]

export async function buildItemRef(
  uploaded: {
    id: string
    itemURL: string
    byteSize: number
    contentHash: string
  },
  payload: ItemPayload,
): Promise<ItemRef> {
  await ensureWasm()
  // Only the fields that reach the manifest — deliberately NOT the whole payload,
  // which also carries the body bytes and the unresolved attachment sources. A
  // Uint8Array serializes as a numbered object, so handing the payload over wholesale
  // would marshal the entire upload through JSON for fields nobody reads.
  const draft = {
    type: payload.type,
    title: payload.title,
    summary: payload.summary,
    mimeType: payload.mimeType,
    durationMs: payload.durationMs,
    filename: payload.filename,
    attachments: payload.attachments,
    facets: payload.facets,
  }
  return JSON.parse(
    manifest_build_item(
      JSON.stringify(uploaded),
      JSON.stringify(draft),
      stamp(),
    ),
  )
}

export async function deletePublishedItem(
  current: ChannelManifest,
  itemID: string,
  // Bytes in this set survive the retract — a file shared with another of your posts,
  // or held by a standalone library pin, isn't yanked out from under it. Callers pass
  // their in-memory scope refs to make the reference-safe prune correct.
  protectedObjectIDs: ReadonlySet<string> = new Set(),
): Promise<{ manifest: ChannelManifest; orphanedObjectIDs: string[] }> {
  await ensureWasm()
  return JSON.parse(
    manifest_delete_item(
      JSON.stringify(current),
      itemID,
      idList(protectedObjectIDs),
      stamp(),
    ),
  )
}

export async function editItem(
  current: ChannelManifest,
  oldItemID: string,
  newItem: ItemRef,
  removedAttachmentObjectIDs?: string[],
): Promise<{
  manifest: ChannelManifest
  item: ItemRef
  orphanedObjectIDs: string[]
}> {
  await ensureWasm()
  return JSON.parse(
    manifest_edit_item(
      JSON.stringify(current),
      oldItemID,
      JSON.stringify(newItem),
      removedAttachmentObjectIDs ?? [],
      stamp(),
    ),
  )
}

export async function appendItemToChannel(
  current: ChannelManifest,
  itemRef: ItemRef,
): Promise<ChannelManifest> {
  await ensureWasm()
  return JSON.parse(
    manifest_append_item(
      JSON.stringify(current),
      JSON.stringify(itemRef),
      stamp(),
    ),
  )
}

// Phase D: the shared capability link carries the author's stable did:dht
// (`pin://<did:dht>#k=<K>`), not the atproto handle — the identity resolves without
// atproto, and non-unique self-asserted handles couldn't resolve globally anyway.
// The `author` slot is either a did:dht or (legacy) an atproto handle.
export function buildSubscribeURL(author: string, channelKey: string): string {
  return `pin://${author}#k=${channelKey}`
}

/** The link to a person: their did:dht with no key, which opens their profile. */
export function buildProfileURL(did: string): string {
  return `pin://${did}`
}

/** Where a link points inside a channel: a post, by when it was published (which an edit
 *  keeps, so a link outlives an edit), and optionally one comment under it, by who wrote it
 *  and when — the pair a comment's address is made from, so a reply needs no chain of
 *  parents to be found. */
export type PostPlace = {
  publishedAt: string
  comment?: { actor: string; createdAt: string }
}

/** The link to a post, or to a comment under one: the channel's link with the place added,
 *  `pin://<did>#k=<K>&p=<publishedAt>[&c=<actor>/<createdAt>]`. It carries the channel's
 *  key, so it opens the whole channel to whoever holds it — which is why no Secret post
 *  offers one. */
export function buildPostURL(
  author: string,
  channelKey: string,
  place: PostPlace,
): string {
  const comment = place.comment
    ? `&c=${place.comment.actor}/${place.comment.createdAt}`
    : ''
  return `${buildSubscribeURL(author, channelKey)}&p=${place.publishedAt}${comment}`
}

/** Any Pin address, as a thing to GO TO.
 *
 *  A `pin://` URL names either a channel (an identity plus the key that locates and
 *  decrypts it) or an identity on its own. Both are places, and opening one is a read —
 *  what relation to have with what you find there is a decision the page carries, not the
 *  link. That is what makes pasting a link the same act as clicking an author in a post or
 *  a channel on somebody's profile, rather than a second way to acquire things.
 *
 *  The channel form is `parseSubscribeURL`'s, unchanged, because links already shared have
 *  to keep working. The identity form is the same URL with no fragment; a post's is the
 *  channel's with the post's place after the key (`buildPostURL`). */
export async function parsePinAddress(url: string): Promise<
  | {
      kind: 'channel'
      authorHandle: string
      didDht?: string
      channelID: string
      channelKey: string
    }
  | { kind: 'identity'; didDht: string }
  | {
      kind: 'post'
      didDht: string
      channelID: string
      channelKey: string
      place: PostPlace
    }
> {
  const trimmed = url.trim()
  const identity = trimmed.match(/^pin:\/\/(did:dht:[^#/?]+)\/?$/)
  if (identity) return { kind: 'identity', didDht: identity[1] }
  // A post or comment: the channel link with `&p=` (and `&c=`) after the key. The key is
  // base64, which has no `&` in it.
  const post = trimmed.match(
    /^(pin:\/\/did:dht:[^#/]+#k=[^&]+)&p=([^&]+)(?:&c=(did:dht:[^/&]+)\/([^&]+))?$/,
  )
  if (post) {
    const [, channelURL, publishedAt, actor, createdAt] = post
    const channel = await parseSubscribeURL(channelURL)
    return {
      kind: 'post',
      didDht: channel.didDht as string,
      channelID: channel.channelID,
      channelKey: channel.channelKey,
      place: {
        publishedAt,
        ...(actor ? { comment: { actor, createdAt } } : {}),
      },
    }
  }
  return { kind: 'channel', ...(await parseSubscribeURL(trimmed)) }
}

export async function parseSubscribeURL(url: string): Promise<{
  // Exactly one of these is set. did:dht form is the Phase D shape; the handle
  // form is still accepted so already-shared links (and the running app's stored
  // subs) keep working through the transition.
  authorHandle: string
  didDht?: string
  channelID: string
  channelKey: string
}> {
  const m = url.trim().match(/^pin:\/\/([^#/]+)#k=(.+)$/)
  if (!m) {
    throw new Error(
      'Invalid Pin link (expected pin://<did:dht|handle>#k=<key>, with &p=<post> after it for a post, or pin://<did:dht>)',
    )
  }
  const [, author, channelKey] = m
  const keyBytes = channelKeyFromBase64(channelKey)
  const channelID = await deriveChannelID(keyBytes)
  return author.startsWith('did:dht:')
    ? { authorHandle: '', didDht: author, channelID, channelKey }
    : { authorHandle: author, channelID, channelKey }
}

/** The owned channels that are advertised in this identity's directory.
 *
 *  MIRRORS `advertised_channels` in `pin-curator`'s identity loop, which is what actually
 *  publishes the list — so the two must agree or your own profile shows you a channel the
 *  world cannot see, or hides one it can. `visibility` is undefined on a channel created
 *  before the field existed, and ABSENT VISIBILITY IS UNKNOWN AND UNKNOWN IS NOT ADVERTISED — guessing public there would enumerate an unlisted channel, the one
 *  thing the directory must never do. */
export function advertisedChannels(
  owned: readonly OwnedChannel[],
): OwnedChannel[] {
  // Public and private both list: a private channel's page is open to anyone and its posts
  // are not. Mirrors `advertised_channels` in the identity loop.
  return owned.filter(
    (c) => c.visibility === 'public' || c.visibility === 'private',
  )
}

/** Whether a channel is one only its members read — private or secret — where being let in
 *  and watching IS following, and its members see each other (John, 2026-10-13). An unknown
 *  visibility is not: it is the caller's to decide which way unknown should fall. */
export function isMembersOnly(visibility: string | undefined): boolean {
  return visibility === 'private' || visibility === 'secret'
}
