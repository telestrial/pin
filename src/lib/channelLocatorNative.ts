// Opening a channel object, as reached from the screen: a sealed manifest blob the doc
// holds, and a private channel's published follower set.
//
// This module exists as a module, rather than callers reaching pin-core directly, so the
// integration tier has something to intercept.
//
// It FORKS BY PLATFORM, and must. Opening a channel only its members may read takes a
// content key held in the doc — climbed to as a member, or derived as its author — and on
// desktop that doc is the native Curator's, which the WebView's wasm never opens. The
// follower audit reads the network, and on desktop the connected Sia session is the native
// one.
//
// Every read passes the session's AppKey, so a channel this identity wrote opens as its
// author and one it is a member of opens with the key it climbed to. Taken here rather
// than from each caller, which would thread one value through every read path.

import {
  channel_audit_followers,
  channel_open_blob,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** What opens a channel object, per platform. */
interface ChannelLocatorTransport {
  openBlob(
    channelKey: Uint8Array,
    author: string,
    blob: string,
    appKeyHex: string | undefined,
  ): Promise<string>
  auditFollowers(
    channelKey: Uint8Array,
    author: string,
    appKeyHex: string | undefined,
    viewer: string | undefined,
  ): Promise<string | null>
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
    openBlob: async (channelKey, author, blob, appKeyHex) => {
      await ensureWasm()
      return channel_open_blob(channelKey, author, blob, appKeyHex)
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
  }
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
