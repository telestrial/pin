// The channel round-trip over Tauri IPC — the desktop half of the seam in
// channelLocatorNative.ts.
//
// The payload shapes are `pin_channel::Published` / `Resolved` serialized by the same
// serde derives the wasm path returns, so both hops deliver one shape and there is no
// per-platform mapping to keep in step.

import type { PublishedLocator, ResolvedLocator } from './channelLocatorNative'

export async function makeTauriChannelLocator() {
  const { invoke } = await import('@tauri-apps/api/core')

  return {
    commitOwnManifest: (
      appKeyHex: string,
      channelKey: Uint8Array,
      manifestJson: string,
    ) =>
      invoke<PublishedLocator>('channel_commit', {
        appKeyHex,
        channelKey: Array.from(channelKey),
        manifestJson,
      }),

    resolveLocator: async (
      channelKey: Uint8Array,
      author: string,
      appKeyHex: string | undefined,
    ) =>
      // Rust's `Option<Resolved>` arrives as null, which the seam reports as null.
      (await invoke<ResolvedLocator | null>('channel_resolve', {
        channelKey: Array.from(channelKey),
        author,
        appKeyHex,
      })) ?? null,

    openBlob: (
      channelKey: Uint8Array,
      author: string,
      blob: string,
      appKeyHex: string | undefined,
    ) =>
      invoke<string>('channel_open_blob', {
        channelKey: Array.from(channelKey),
        author,
        blob,
        appKeyHex,
      }),

    auditFollowers: async (
      channelKey: Uint8Array,
      author: string,
      appKeyHex: string | undefined,
      viewer: string | undefined,
    ) =>
      (await invoke<string | null>('channel_audit_followers', {
        channelKey: Array.from(channelKey),
        author,
        appKeyHex,
        viewer,
      })) ?? null,
  }
}
