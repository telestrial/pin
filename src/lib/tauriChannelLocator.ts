// The channel round-trip over Tauri IPC — the desktop half of the seam in
// channelLocatorNative.ts.
//
// The payload shapes are `pin_channel::Published` / `Resolved` serialized by the same
// serde derives the wasm path returns, so both hops deliver one shape and there is no
// per-platform mapping to keep in step.

import type {
  ObjectAt,
  PublishedLocator,
  ResolvedLocator,
} from './channelLocatorNative'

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

    resolveProfile: async (channelKey: Uint8Array, author: string) =>
      (await invoke<string | null>('channel_resolve_profile', {
        channelKey: Array.from(channelKey),
        author,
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

    republishPointer: (channelKey: Uint8Array, itemURL: string) =>
      invoke<void>('channel_republish_pointer', {
        channelKey: Array.from(channelKey),
        itemUrl: itemURL,
      }),

    markDeleted: (channelKey: Uint8Array) =>
      invoke<void>('channel_mark_deleted', {
        channelKey: Array.from(channelKey),
      }),

    resolveConversationsUrl: async (
      channelKey: Uint8Array,
      author: string,
      appKeyHex: string | undefined,
    ) =>
      (await invoke<ObjectAt | null>('channel_resolve_conversations_url', {
        channelKey: [...channelKey],
        author,
        appKeyHex,
      })) ?? null,
    fetchConversations: (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
      appKeyHex: string | undefined,
    ) =>
      invoke<string>('channel_fetch_conversations', {
        channelKey: [...channelKey],
        author,
        itemUrl: itemURL,
        appKeyHex,
      }),
    resolveTalliesUrl: async (
      channelKey: Uint8Array,
      author: string,
      appKeyHex: string | undefined,
    ) =>
      (await invoke<ObjectAt | null>('channel_resolve_tallies_url', {
        channelKey: Array.from(channelKey),
        author,
        appKeyHex,
      })) ?? null,

    fetchTallies: (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
      appKeyHex: string | undefined,
    ) =>
      invoke<string>('channel_fetch_tallies', {
        channelKey: Array.from(channelKey),
        author,
        itemUrl: itemURL,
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

    fetchFollowerCount: async (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
    ) =>
      (await invoke<number | null>('channel_fetch_follower_count', {
        channelKey: Array.from(channelKey),
        author,
        itemUrl: itemURL,
      })) ?? null,
  }
}
