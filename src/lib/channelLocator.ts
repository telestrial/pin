// Phase D per-channel read surface: how a reader finds + reads one channel's
// content without atproto. Each channel is mirrored to its OWN Sia object (manifest
// encrypted under K) and located by a per-channel pkarr record whose key derives
// from K. A reader holding K (from the subscribe URL) derives the same locator,
// resolves the Sia pointer off the DHT, downloads the object, and decrypts with K.
// K both LOCATES and DECRYPTS — the same capability shape as a Sia share URL.
//
// This is the cross-user replacement for `fetchChannel`'s atproto getRecord. It is
// per-channel (not whole-doc) on purpose: iroh-docs' capability grain is the
// namespace and Pin's is per-channel K, so obscure channels stay unenumerable — you
// can't derive a channel's locator without its K.

import { channel_read_error_kind } from '../../crates/pin-core/pkg/pin_core.js'
import { channelKeyFromBase64 } from '../core/crypto'
import {
  ChannelDeletedError,
  ChannelGoneError,
  ChannelKeyNotHeldError,
  type FetchChannel,
} from '../core/feed'
import { CHANNEL_MANIFEST_VERSION, type ChannelManifest } from '../core/types'
import { ensureWasm } from '../core/wasm'
import { warmChannelConversations } from './channelConversations'
import {
  commitOwnManifest,
  openBlob,
  resolveLocator,
  resolveProfile,
} from './channelLocatorNative'
import { warmChannelTallies } from './channelTallies'
import { deleteRecord, getRecord, openDocs, putRecord } from './docs'
import { deriveDidDht } from './pkarr'

// Collection in the shared iroh-docs doc where resolved subscribed-channel
// manifests are cached (the resolution-ladder "keep" step). Value = the EXACT Sia
// ciphertext (opaque bytes under the subscribed channel's K), so a reader decrypts
// it identically to a fresh resolve — no second code path, and whatever writes it
// stays content-blind. Keyed by channelID.
const SUB_COLLECTION = 'sub'

// And where an OWNED channel's manifest is recorded. Separate from `sub` because the
// two answer different questions — what I follow, versus what I publish — and only
// one of them is mine to rewrite.
const OWN_COLLECTION = 'channel'

/** Decrypt + parse a channel-manifest ciphertext blob with K, checking that `author`
 *  signed it and that its version is one this reads. The blob is exactly what the Sia
 *  object holds (and what `sub/<id>` caches), so the fresh-resolve and cached-read paths
 *  decode and check identically. */
export async function decodeChannelManifest(
  kBytes: Uint8Array,
  author: string,
  ciphertext: Uint8Array,
): Promise<ChannelManifest> {
  const manifest = JSON.parse(
    await openBlob(kBytes, author, new TextDecoder().decode(ciphertext)),
  )
  if (manifest?.version !== CHANNEL_MANIFEST_VERSION) {
    throw new Error(
      `Unsupported channel manifest version (got ${manifest?.version}, expected ${CHANNEL_MANIFEST_VERSION})`,
    )
  }
  return manifest as ChannelManifest
}

/** Resolve a channel from its K, returning BOTH the parsed manifest and the raw
 *  ciphertext bytes (so a caller can cache the exact blob), and whether it was read from
 *  a held URL rather than from what the pointer says now. Null when the locator isn't
 *  published / resolvable and nothing is held for it. */
export async function resolveChannelBytes(
  channelKeyB64: string,
  author: string,
): Promise<{
  manifest: ChannelManifest
  ciphertext: Uint8Array
  held: boolean
} | null> {
  let resolved: Awaited<ReturnType<typeof resolveLocator>>
  try {
    resolved = await resolveLocator(channelKeyFromBase64(channelKeyB64), author)
  } catch (e) {
    throw await typedReadError(e)
  }
  if (!resolved) return null

  const manifest = JSON.parse(resolved.manifestJson)
  if (manifest?.version !== CHANNEL_MANIFEST_VERSION) {
    throw new Error(
      `Unsupported channel manifest version (got ${manifest?.version}, expected ${CHANNEL_MANIFEST_VERSION})`,
    )
  }
  return {
    manifest: manifest as ChannelManifest,
    // The blob as the doc cache stores it — byte-identical to what came off Sia, since
    // it is ASCII base64.
    ciphertext: new TextEncoder().encode(resolved.blob),
    held: resolved.held,
  }
}

/** A channel read's error as `ChannelDeletedError` or `ChannelGoneError` when the Curator
 *  says it is one (`pin_channel::read_error_kind`), `ChannelKeyNotHeldError` when it is a
 *  members-only channel this identity holds no key for (`isKeyNotHeld`), unchanged
 *  otherwise. */
async function typedReadError(e: unknown): Promise<unknown> {
  const message = e instanceof Error ? e.message : String(e)
  if (isKeyNotHeld(message)) return new ChannelKeyNotHeldError(message)
  await ensureWasm()
  switch (channel_read_error_kind(message)) {
    case 'deleted':
      return new ChannelDeletedError(message)
    case 'gone':
      return new ChannelGoneError(message)
    default:
      return e
  }
}

/** What a channel's page shows to somebody who may not read its posts. */
export type ChannelProfile = Pick<
  ChannelManifest,
  'name' | 'description' | 'avatar' | 'cover' | 'visibility'
>

/** A channel's profile, read with K alone: what its page shows to somebody who is not a
 *  member. Null when nothing is published or the channel shows no page — a secret one.
 *  Throws when the read fails, which is not the same as there being nothing to show. */
export async function resolveChannelProfile(
  channelKeyB64: string,
  author: string,
): Promise<ChannelProfile | null> {
  const json = await resolveProfile(channelKeyFromBase64(channelKeyB64), author)
  return json === null ? null : (JSON.parse(json) as ChannelProfile)
}

/** Whether a resolve failed because this identity holds no key for a members-only
 *  channel, as opposed to failing to reach it.
 *
 *  Both readings come after the author's signature over the head has verified, so the
 *  object is genuine and only unreadable here: `pin_channel::open` answers "no read key"
 *  when nothing beyond K was offered, and `open_channel_object` answers "no content key
 *  held" when the doc holds no key climbed to that epoch. Each string is pinned by a Rust
 *  test where it is produced (`an_object_without_a_read_key_does_not_open_with_k`, and the
 *  climb test in `membership.rs`), so a change there fails a test there. Errors cross
 *  both the wasm and the Tauri seam as strings, which is why this reads text. */
export function isKeyNotHeld(err: unknown): boolean {
  const text = String(err)
  return (
    text.includes('no read key for epoch') ||
    text.includes('no content key held')
  )
}

/** Reader side: resolve a channel from its K and its author's did. Derive the locator →
 *  resolve the Sia pointer off the DHT → download + decrypt with K, refusing a manifest
 *  the author did not sign. Returns null when the locator isn't published / resolvable. */
export async function resolveChannelViaLocator(
  channelKeyB64: string,
  author: string,
): Promise<ChannelManifest | null> {
  const resolved = await resolveChannelBytes(channelKeyB64, author)
  return resolved ? resolved.manifest : null
}

/** Cache a resolved subscribed-channel manifest into the shared iroh-docs doc, so
 *  other instances/tabs (and later reads) land higher on the resolution ladder.
 *  Best-effort — the cache is an optimization, never load-bearing; a failed write
 *  just gets re-seeded by the next resolve. `openDocs` is memoized, so calling it
 *  per cache is cheap. */
async function cacheSubscribedManifest(
  appKeyHex: string,
  channelID: string,
  ciphertext: Uint8Array,
): Promise<void> {
  try {
    await openDocs(appKeyHex)
    await putRecord(SUB_COLLECTION, channelID, ciphertext)
  } catch {
    // Doc unavailable / write failed — a re-resolve re-caches next time.
  }
}

/** An owned channel's manifest as the doc has it, or null when the doc doesn't hold
 *  one (a fresh device, or a channel published before this record existed). */
export async function readOwnManifest(
  appKeyHex: string,
  channelID: string,
  channelKey: string,
): Promise<ChannelManifest | null> {
  try {
    await openDocs(appKeyHex)
    const stored = await getRecord(OWN_COLLECTION, channelID)
    if (!stored) return null
    // Signed by this identity, whose did the AppKey derives.
    const { did } = await deriveDidDht(Uint8Array.fromHex(appKeyHex))
    return await decodeChannelManifest(
      channelKeyFromBase64(channelKey),
      did,
      stored,
    )
  } catch {
    return null
  }
}

/** Forget an owned channel's manifest — for a retract, so the record doesn't outlive
 *  the channel. */
export async function forgetOwnManifest(
  appKeyHex: string,
  channelID: string,
): Promise<void> {
  try {
    await openDocs(appKeyHex)
    await deleteRecord(OWN_COLLECTION, channelID)
  } catch {
    // A stray record is small, sealed, and overwritten by the next publish.
  }
}

/** A `FetchChannel` that reads a channel purely from its pkarr locator (no
 *  atproto). Channels are locator-native now, so a miss/error is a genuine
 *  read failure — it throws, and `buildHomeFeed` records it as a channel error
 *  (rather than silently masking a DHT/Sia problem behind an atproto read that
 *  no longer has anything to serve). The author identifier is the did every
 *  manifest is checked against. */
export function makeLocatorReader(): FetchChannel {
  return async (author, channelID, channelKey) => {
    const manifest = await resolveChannelViaLocator(channelKey, author)
    if (!manifest) {
      throw new Error(`Channel ${channelID} not resolvable (no locator)`)
    }
    return manifest
  }
}

/** Read a subscribed channel's manifest from the shared-doc cache (`sub/<id>`),
 *  decrypting the cached ciphertext with K. Null when there's no cached record
 *  (or it won't decode — fall through to a fresh resolve).
 *
 *  Exported because the feed is not the only screen that reads somebody's channel: a
 *  profile page draws a hero card per advertised channel, and the ones you subscribe to
 *  are already here. The pull loop is this record's only writer — it sweeps `sub/` down
 *  to the subscription set every pass (`drop_unsubscribed`) — so a reader outside the
 *  feed reads it and does not write back. */
export async function readCachedManifest(
  appKeyHex: string,
  channelID: string,
  channelKey: string,
  author: string,
): Promise<ChannelManifest | null> {
  try {
    await openDocs(appKeyHex)
    const cached = await getRecord(SUB_COLLECTION, channelID)
    if (!cached) return null
    return await decodeChannelManifest(
      channelKeyFromBase64(channelKey),
      author,
      cached,
    )
  } catch {
    return null
  }
}

/** The feed-path reader (resolution-ladder, all three rungs). For a SUBSCRIBED
 *  (not-owned) channel it prefers the shared-doc cache (`sub/<channelID>`) — fast,
 *  no network — falling through to a fresh locator resolve (+ cache-back) on a
 *  miss. The eager pull loop (useSubscriptionPull) keeps that cache fresh, so the
 *  cached read isn't stuck-stale; a cold-open tab whose loop hasn't run yet just
 *  takes the fresh-resolve path (today's behavior) and seeds the cache.
 *
 *  OWNED channels skip the cache and always resolve fresh: their freshest state is
 *  local (reflected on publish), and buildHomeFeed uses a successful read verbatim,
 *  so serving a stale cache for an own channel would clobber a just-published post.
 *
 *  `fresh` (an explicit user Refresh) also skips the cache. Without that, Refresh —
 *  the only control a reader has — could never be newer than the last background
 *  pass, which is a worse deal than the always-resolve reads the cache replaced.
 *  It still caches the result, so the fast path stays warm.
 *
 *  Falls back to a plain resolve (via `makeLocatorReader`) when there's no
 *  appKeyHex to open the doc with. */
export function makeCachingLocatorReader(
  appKeyHex: string,
  ownedChannelIDs: ReadonlySet<string>,
): FetchChannel {
  return async (author, channelID, channelKey, fresh) => {
    if (!fresh) {
      // Owned channels read their own record, subscribed ones read the cache. The
      // owned read used to be excluded from caching entirely, because a stale cache
      // could clobber a post you'd just published — but `channel/<id>` is written as
      // part of the commit, so it cannot lag a local publish. What it CAN carry is a
      // rewrite from elsewhere: the Curator's repack, or another of your devices.
      const stored = ownedChannelIDs.has(channelID)
        ? await readOwnManifest(appKeyHex, channelID, channelKey)
        : await readCachedManifest(appKeyHex, channelID, channelKey, author)
      if (stored) return stored
    }
    const resolved = await resolveChannelBytes(channelKey, author)
    if (!resolved) {
      throw new Error(`Channel ${channelID} not resolvable (no locator)`)
    }
    // A held read is what this identity read before, not what the pointer says now, so it
    // is not cached as though it were.
    if (!ownedChannelIDs.has(channelID) && !resolved.held) {
      void cacheSubscribedManifest(appKeyHex, channelID, resolved.ciphertext)
    }
    // Counts and conversations travel with the channel they belong to: a read that had to
    // go to the network for the posts is exactly the read whose engagement isn't cached
    // either. Owned channels included — the engagement loop fills their cache, and a screen
    // open before it has run would otherwise show a post with nothing beside it.
    void warmChannelTallies(appKeyHex, channelID, channelKey, author)
    void warmChannelConversations(
      appKeyHex,
      channelID,
      channelKey,
      author,
      resolved.manifest,
    )
    return resolved.manifest
  }
}

/** Commit a channel's manifest as its canonical published state, through the Curator:
 *  the Sia object under K, the K-derived pkarr locator, the publish state the keep-alive
 *  re-signs the pointer from, and the sealed blob in the doc under `channel/<id>` — which
 *  the screen reads, since a manifest can be rewritten by something other than this tab
 *  (repack swaps item URLs) and the doc is how that reaches it. Awaited: when it resolves,
 *  the object and the pointer are both live and the doc says so.
 *
 *  Keep-two: the generation this supersedes stays alive for a reader still handed the
 *  previous pointer, and the one before it is reclaimed. */
export async function commitChannelManifest(
  appKeyHex: string,
  channelKeyB64: string,
  manifest: ChannelManifest,
): Promise<void> {
  await commitOwnManifest(
    appKeyHex,
    channelKeyFromBase64(channelKeyB64),
    JSON.stringify(manifest),
  )
}
