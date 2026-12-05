// Opening a channel object MUST run natively on desktop.
//
// This is a regression guard for a real break, not a hypothetical: when the channel
// round-trip first moved into Rust it called pin-core's wasm on both platforms, and on
// desktop the wasm session and doc are never opened — the native backend holds them. So
// every channel read on desktop failed instantly, while web was perfectly green.
//
// The integration tier can't catch it: it runs non-Tauri, so it always takes the web path.
// Hence a unit test that flips the platform.

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('./openExternal', () => ({ inTauri: () => true }))

const openBlob = vi.fn(async () => '{"name":"x"}')

vi.mock('./tauriChannelLocator', () => ({
  makeTauriChannelLocator: async () => ({ openBlob }),
}))

// If the seam reaches wasm under Tauri, these throw rather than silently passing —
// which is the failure mode being guarded against.
vi.mock('../core/wasm', () => ({
  ensureWasm: async () => {
    throw new Error('the wasm doc is not open on desktop')
  },
}))
vi.mock('../../crates/pin-core/pkg/pin_core.js', () => ({
  channel_open_blob: () => {
    throw new Error('reached wasm on desktop')
  },
  channel_audit_followers: () => {
    throw new Error('reached wasm on desktop')
  },
}))

describe('opening a channel object under Tauri', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('opens through the native backend, with the session AppKey', async () => {
    const mod = await import('./channelLocatorNative')
    // The session's AppKey rides along, so a channel only its members may read opens with
    // the key the doc holds for it.
    const { useAuthStore } = await import('../stores/auth')
    const appKeyHex = 'ab'.repeat(32)
    useAuthStore.setState({ storedKeyHex: appKeyHex })
    const key = new Uint8Array(32)
    await expect(mod.openBlob(key, 'did:dht:x', 'blob')).resolves.toBe(
      '{"name":"x"}',
    )
    expect(openBlob).toHaveBeenCalledWith(key, 'did:dht:x', 'blob', appKeyHex)
  })
})
