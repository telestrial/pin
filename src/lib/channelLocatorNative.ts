// The channel round-trip, as reached from the browser.
//
// Thin wrappers over pin-core, whose sequencing lives in `pin_channel` so the Curator
// can resolve subscribed channels natively for its pull loop without that sequence being
// written twice. Sealing under K, uploading the bytes, deriving the locator from K and
// signing the pointer is an ORDER whose steps are individually meaningless — publish the
// pointer before the bytes land and a reader resolves to nothing — which is why it moved
// as a unit rather than as pieces.
//
// This module exists as a module, rather than callers reaching pin-core directly, so the
// integration tier has something to intercept. Both halves of the round-trip are internal
// to Rust now: it uses the Rust Sia session, not the `SiaClient` the tests inject, and it
// talks to pkarr itself. So neither of the old interception points reaches it, and a fake
// has to stand in at this boundary — the whole round-trip — or not at all.
//
// It also FORKS BY PLATFORM, and must: the connected Sia session lives wherever the app
// put it, and on desktop that is the native backend, not the WebView. `connectSiaClient`
// hands the AppKey to Tauri there and never connects the wasm session, so reaching the
// wasm round-trip on desktop fails instantly with "Sia is not connected" — which is
// exactly how it broke when this first shipped. Running it natively also gives both halves
// the better transport: native QUIC for the Sia object, and the Mainline DHT directly for
// the pointer instead of relays whose read-after-write lag runs to minutes.
//
// `openBlob` forks too. Opening a channel only its members may read takes a content key
// held in the doc — climbed to as a member, or derived as its author — and on desktop that
// doc is the native Curator's, which the WebView's wasm never opens.
//
// Every read passes the session's AppKey, so a channel this identity wrote opens as its
// author and one it is a member of opens with the key it climbed to. Taken here rather
// than from each caller, which would thread one value through every read path.

import {
  channel_audit_followers,
  channel_commit,
  channel_fetch_conversations,
  channel_fetch_follower_count,
  channel_fetch_tallies,
  channel_mark_deleted,
  channel_open_blob,
  channel_republish_pointer,
  channel_resolve,
  channel_resolve_conversations_url,
  channel_resolve_profile,
  channel_resolve_tallies_url,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** Where a committed manifest ended up. `blob` is the sealed object exactly as uploaded,
 *  which the Curator records in the doc. */
export type PublishedLocator = {
  locatorKey: string
  objectId: string
  itemURL: string
  blob: string
}

/** A resolved channel: the manifest's JSON, plus the exact blob it was sealed in so a
 *  caller can cache that blob verbatim. `held` when it was read from a URL this identity
 *  held because the pointer named nothing or nobody answered (`pin_curator::ladder`):
 *  shown, never cached as current. Mirrors `pin_channel::Resolved`. */
export type ResolvedLocator = {
  manifestJson: string
  blob: string
  held: boolean
}

/** Where one of a channel's objects (its tallies, its conversations) is. `held` when read
 *  from a URL this identity held because the pointer named nothing or nobody answered:
 *  shown, never cached as current. Mirrors `pin_curator::ObjectAt`. */
export type ObjectAt = {
  url: string
  held: boolean
}

/** The session-bound half of the round-trip, per platform. */
interface ChannelLocatorTransport {
  commitOwnManifest(
    appKeyHex: string,
    channelKey: Uint8Array,
    manifestJson: string,
  ): Promise<PublishedLocator>
  resolveLocator(
    channelKey: Uint8Array,
    author: string,
    appKeyHex: string | undefined,
  ): Promise<ResolvedLocator | null>
  openBlob(
    channelKey: Uint8Array,
    author: string,
    blob: string,
    appKeyHex: string | undefined,
  ): Promise<string>
  resolveProfile(channelKey: Uint8Array, author: string): Promise<string | null>
  republishPointer(channelKey: Uint8Array, itemURL: string): Promise<void>
  markDeleted(channelKey: Uint8Array): Promise<void>
  resolveTalliesUrl(
    channelKey: Uint8Array,
    author: string,
    appKeyHex: string | undefined,
  ): Promise<ObjectAt | null>
  fetchTallies(
    channelKey: Uint8Array,
    author: string,
    itemURL: string,
    appKeyHex: string | undefined,
  ): Promise<string>
  fetchFollowerCount(
    channelKey: Uint8Array,
    author: string,
    itemURL: string,
  ): Promise<number | null>
  auditFollowers(
    channelKey: Uint8Array,
    author: string,
    appKeyHex: string | undefined,
    viewer: string | undefined,
  ): Promise<string | null>
  resolveConversationsUrl(
    channelKey: Uint8Array,
    author: string,
    appKeyHex: string | undefined,
  ): Promise<ObjectAt | null>
  fetchConversations(
    channelKey: Uint8Array,
    author: string,
    itemURL: string,
    appKeyHex: string | undefined,
  ): Promise<string>
}

/** The signed-in identity's AppKey, for opening what only it may read. Imported at call
 *  time because the auth store reaches back into the channel modules. */
async function appKeyHex(): Promise<string | undefined> {
  const { useAuthStore } = await import('../stores/auth')
  return useAuthStore.getState().storedKeyHex ?? undefined
}

let transportP: Promise<ChannelLocatorTransport> | null = null

function transport(): Promise<ChannelLocatorTransport> {
  if (!transportP) transportP = buildTransport()
  return transportP
}

async function buildTransport(): Promise<ChannelLocatorTransport> {
  if (inTauri()) {
    // Dynamically imported so its `@tauri-apps/api` import never enters the web bundle
    // (same pattern as connectSiaClient / pkarrTransport / docs).
    const { makeTauriChannelLocator } = await import('./tauriChannelLocator')
    return makeTauriChannelLocator()
  }
  return {
    commitOwnManifest: async (appKeyHex, channelKey, manifestJson) => {
      await ensureWasm()
      return JSON.parse(
        await channel_commit(appKeyHex, channelKey, manifestJson),
      ) as PublishedLocator
    },
    resolveLocator: async (channelKey, author, appKeyHex) => {
      await ensureWasm()
      const json = await channel_resolve(channelKey, author, appKeyHex)
      return json === undefined ? null : (JSON.parse(json) as ResolvedLocator)
    },
    openBlob: async (channelKey, author, blob, appKeyHex) => {
      await ensureWasm()
      return channel_open_blob(channelKey, author, blob, appKeyHex)
    },
    resolveProfile: async (channelKey, author) => {
      await ensureWasm()
      return (await channel_resolve_profile(channelKey, author)) ?? null
    },
    republishPointer: async (channelKey, itemURL) => {
      await ensureWasm()
      return channel_republish_pointer(channelKey, itemURL)
    },
    markDeleted: async (channelKey) => {
      await ensureWasm()
      return channel_mark_deleted(channelKey)
    },
    resolveTalliesUrl: async (channelKey, author, appKeyHex) => {
      await ensureWasm()
      const json = await channel_resolve_tallies_url(
        channelKey,
        author,
        appKeyHex,
      )
      return json === undefined ? null : (JSON.parse(json) as ObjectAt)
    },
    fetchTallies: async (channelKey, author, itemURL, appKeyHex) => {
      await ensureWasm()
      return channel_fetch_tallies(channelKey, author, itemURL, appKeyHex)
    },
    auditFollowers: async (channelKey, author, appKeyHex, viewer) => {
      await ensureWasm()
      return (
        (await channel_audit_followers(
          channelKey,
          author,
          appKeyHex,
          viewer,
        )) ?? null
      )
    },
    fetchFollowerCount: async (channelKey, author, itemURL) => {
      await ensureWasm()
      return (
        (await channel_fetch_follower_count(channelKey, author, itemURL)) ??
        null
      )
    },
    resolveConversationsUrl: async (channelKey, author, appKeyHex) => {
      await ensureWasm()
      const json = await channel_resolve_conversations_url(
        channelKey,
        author,
        appKeyHex,
      )
      return json === undefined ? null : (JSON.parse(json) as ObjectAt)
    },
    fetchConversations: async (channelKey, author, itemURL, appKeyHex) => {
      await ensureWasm()
      return channel_fetch_conversations(channelKey, author, itemURL, appKeyHex)
    },
  }
}

/** Commit an owned channel's manifest through the Curator (`pin_curator::
 *  commit_own_manifest`): seal it as its author, upload it, sign the pointer, record the
 *  publish state and the blob in the doc, reclaim the generation two back, and ask
 *  delivery. */
export async function commitOwnManifest(
  appKeyHex: string,
  channelKey: Uint8Array,
  manifestJson: string,
): Promise<PublishedLocator> {
  return (await transport()).commitOwnManifest(
    appKeyHex,
    channelKey,
    manifestJson,
  )
}

/** Read a channel from K, refusing a manifest its author did not sign. `author` is the
 *  channel's did:dht — K locates and decrypts, but anyone holding it can publish under its
 *  locator, so what K finds is believed only when the author's key signed it. Null when
 *  the locator resolves to nothing: the channel may never have been published, or its
 *  record may have aged off the DHT. */
export async function resolveLocator(
  channelKey: Uint8Array,
  author: string,
): Promise<ResolvedLocator | null> {
  return (await transport()).resolveLocator(
    channelKey,
    author,
    await appKeyHex(),
  )
}

/** What a channel's page shows to somebody holding only K: its profile JSON, checked
 *  against `author`. Null when nothing is published, or when the channel shows no page to
 *  anyone who is not a member. */
export async function resolveProfile(
  channelKey: Uint8Array,
  author: string,
): Promise<string | null> {
  return (await transport()).resolveProfile(channelKey, author)
}

/** Point a deleted channel's locator at the deleted marker, so a reader learns it is
 *  deleted rather than finding a pointer to reclaimed bytes. */
export async function markChannelDeleted(
  channelKey: Uint8Array,
): Promise<void> {
  return (await transport()).markDeleted(channelKey)
}

/** Re-sign a channel's current pointer to refresh its TTL, minting no new object. */
export async function republishPointer(
  channelKey: Uint8Array,
  itemURL: string,
): Promise<void> {
  return (await transport()).republishPointer(channelKey, itemURL)
}

/** Where a channel's tallies are, read along the ladder (`pin_curator::locate_tallies`), or
 *  null when none are published and none are held — which is ordinary and common, since a
 *  channel nobody has endorsed has no tallies object.
 *
 *  Split from the fetch because the URL is a content address: a caller holding the one it
 *  last read knows from this alone that the counts are unchanged, and skips the download. */
export async function resolveTalliesUrl(
  channelKey: Uint8Array,
  author: string,
): Promise<ObjectAt | null> {
  return (await transport()).resolveTalliesUrl(
    channelKey,
    author,
    await appKeyHex(),
  )
}

/** Download and open a channel's tallies at a URL already resolved for it, returning the
 *  subject-to-tally map as JSON. */
export async function fetchTallies(
  channelKey: Uint8Array,
  author: string,
  itemURL: string,
): Promise<string> {
  return (await transport()).fetchTallies(
    channelKey,
    author,
    itemURL,
    await appKeyHex(),
  )
}

/** A channel's follower count from the head of its tallies at a URL already resolved for
 *  it — what somebody holding only K may know of a private channel. Null when the tallies
 *  carry none, which is every channel's but a private one's. */
export async function fetchFollowerCount(
  channelKey: Uint8Array,
  author: string,
  itemURL: string,
): Promise<number | null> {
  return (await transport()).fetchFollowerCount(channelKey, author, itemURL)
}

/** Who follows a private channel, read from its published tallies and checked by
 *  pin-curator's `followers::audit_followers`: JSON, or null when no tallies are
 *  published. `viewer` is this identity's did when it follows the channel. */
export async function auditFollowers(
  channelKey: Uint8Array,
  author: string,
  viewer: string | undefined,
): Promise<string | null> {
  return (await transport()).auditFollowers(
    channelKey,
    author,
    await appKeyHex(),
    viewer,
  )
}

/** Where a channel's conversations are, read along the ladder
 *  (`pin_curator::locate_conversations`), or null when none are published and none are held
 *  — a channel nobody has commented on. */
export async function resolveConversationsUrl(
  channelKey: Uint8Array,
  author: string,
): Promise<ObjectAt | null> {
  return (await transport()).resolveConversationsUrl(
    channelKey,
    author,
    await appKeyHex(),
  )
}

/** Download and open a channel's conversations at a URL already resolved for it, returning
 *  the subject-to-conversation map as JSON. */
export async function fetchConversations(
  channelKey: Uint8Array,
  author: string,
  itemURL: string,
): Promise<string> {
  return (await transport()).fetchConversations(
    channelKey,
    author,
    itemURL,
    await appKeyHex(),
  )
}

/** Open a sealed manifest blob with K, returning its JSON, and refusing one `author` did
 *  not sign. The path a CACHED copy takes, so a cached read and a fresh resolve decode
 *  and check through the same code. */
export async function openBlob(
  channelKey: Uint8Array,
  author: string,
  blob: string,
): Promise<string> {
  return (await transport()).openBlob(
    channelKey,
    author,
    blob,
    await appKeyHex(),
  )
}
