// Opening a channel object over Tauri IPC — the desktop half of the seam in
// channelLocatorNative.ts.

export async function makeTauriChannelLocator() {
  const { invoke } = await import('@tauri-apps/api/core')

  return {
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
