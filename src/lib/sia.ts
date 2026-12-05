// The two things the screen reaches Sia for itself: connecting this identity's session,
// and reading an item's bytes by its share URL. Everything that writes, deletes or lists
// is the Curator's, through its commands and reads.
//
// Both platforms run the same Rust Sia layer; only the hop differs. The browser connects
// pin-sia's session inside its wasm module and talks to it directly; the desktop hands
// the key to the native backend and talks to it over IPC, which keeps Sia out of the
// WebView entirely (native QUIC, and WebView2 rejects the SDK's byte-stream download).
//
// `@tauri-apps/api` is imported dynamically so it never enters the web bundle (same
// pattern as openExternal / curator).

import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** Connect this identity's Sia session. Throws when the indexer does not know the key. */
export async function connectSia(
  appKeyHex: string,
  indexerURL: string,
): Promise<void> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('sia_connect', { appKeyHex, indexerUrl: indexerURL })
    return
  }
  await ensureWasm()
  const { sia_connect } = await import('../../crates/pin-core/pkg/pin_core.js')
  if (!(await sia_connect(appKeyHex, indexerURL))) {
    throw new Error('The indexer does not recognize this app key')
  }
}

/** An item's bytes, read by its share URL through the connected session. */
export async function downloadItem(url: string): Promise<Uint8Array> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return new Uint8Array(
      await invoke<ArrayBuffer>('sia_download_item', { url }),
    )
  }
  await ensureWasm()
  const { sia_download_item } = await import(
    '../../crates/pin-core/pkg/pin_core.js'
  )
  return sia_download_item(url)
}
