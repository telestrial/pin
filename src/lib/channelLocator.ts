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
import { read } from './api'
import { openBlob } from './channelLocatorNative'
import { getRecord, openDocs } from './docs'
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

/** A channel read's error as `ChannelDeletedError` or `ChannelGoneError` when the Curator
 *  says it is one (`pin_channel::read_error_kind`), `ChannelKeyNotHeldError` when it is a
 *  members-only channel this identity holds no key for (`isKeyNotHeld`), unchanged
 *  otherwise. */
export async function typedReadError(e: unknown): Promise<unknown> {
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

/** Read a subscribed channel's manifest from the shared-doc cache (`sub/<id>`),
 *  decrypting the cached ciphertext with K. Null when there's no cached record
 *  (or it won't decode — fall through to a fresh resolve).
 *
 *  For a profile page, which draws a hero card per advertised channel, and the ones you
 *  read are already here. The pull loop is this record's only writer — it sweeps `sub/`
 *  down to the read set every pass (`drop_unsubscribed`) — so a reader reads it and does
 *  not write back. */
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

/** The feed's reader: a channel this identity owns or reads, read by the Curator
 *  (`read: 'channel'`). The Curator answers from what it holds — an owned channel's own
 *  record, the pull loop's cache — or, on `fresh` or when nothing is held, reads the
 *  channel now and caches it, its counts and its conversations as a pull pass would. So
 *  this side reads, and writes nothing.
 *
 *  The subscription's author and key are not sent: the Curator holds both for any channel
 *  it owns or reads. A failure throws typed as the feed needs it — deleted, gone, a key
 *  not held — from the Curator's message. */
export function makeCuratorChannelReader(): FetchChannel {
  return async (_author, channelID, _channelKey, fresh) => {
    const answer = await read({
      read: 'channel',
      channelID,
      ...(fresh ? { fresh: true } : {}),
    })
    if (answer.error)
      throw await typedReadError(new Error(answer.error.message))
    const manifest = JSON.parse(answer.ok)
    if (manifest?.version !== CHANNEL_MANIFEST_VERSION) {
      throw new Error(
        `Unsupported channel manifest version (got ${manifest?.version}, expected ${CHANNEL_MANIFEST_VERSION})`,
      )
    }
    return manifest as ChannelManifest
  }
}
