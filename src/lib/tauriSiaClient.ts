// The desktop SiaClient: item bytes read natively by the Rust backend
// (src-tauri/src/sia.rs) over Tauri IPC. The fork lives in connectSiaClient.ts, which
// imports this module only under Tauri, so `@tauri-apps/api` never enters the web bundle.
//
// Reading natively is also what gets round WebView2, which rejects the SDK's
// byte-stream download.

import type { SiaClient } from '../core/siaClient'

export async function makeTauriSiaClient(
  appKeyHex: string,
  indexerURL: string,
  // Captured from the WASM AppKey at connect time so appKeyPublicKey() stays
  // synchronous AND its string format matches the web client exactly.
  publicKey: string,
): Promise<SiaClient> {
  const { invoke } = await import('@tauri-apps/api/core')
  await invoke('sia_connect', { appKeyHex, indexerUrl: indexerURL })

  return {
    downloadItem: async (url) => {
      const buf = await invoke<ArrayBuffer>('sia_download_item', { url })
      return new Uint8Array(buf)
    },
    appKeyPublicKey: () => publicKey,
  }
}
