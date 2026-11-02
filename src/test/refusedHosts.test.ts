import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installRefusedHosts } from '../lib/refusedHosts'

// A stand-in for the browser's WebTransport whose handshake each test settles by hand.
type Settle = { resolve: () => void; reject: () => void }
let opened: string[] = []
let settles: Settle[] = []

class FakeTransport {
  ready: Promise<void>
  constructor(url: string | URL) {
    opened.push(String(url))
    let settle: Settle = { resolve: () => {}, reject: () => {} }
    this.ready = new Promise<void>((resolve, reject) => {
      settle = { resolve, reject: () => reject(new Error('handshake failed')) }
    })
    settles.push(settle)
  }
}

const host = (h: string) => `https://${h}/sia/rhp/v4`
const dial = (url: string) =>
  new (globalThis.WebTransport as unknown as new (u: string) => FakeTransport)(
    url,
  )
const flush = () => new Promise((r) => setTimeout(r, 0))

describe('refused hosts', () => {
  const original = globalThis.WebTransport

  beforeEach(() => {
    opened = []
    settles = []
    localStorage.clear()
    vi.spyOn(console, 'info').mockImplementation(() => {})
    globalThis.WebTransport = FakeTransport as unknown as typeof WebTransport
    installRefusedHosts()
  })

  afterEach(() => {
    globalThis.WebTransport = original
    vi.restoreAllMocks()
  })

  it('skips a host whose handshake failed after another host connected', async () => {
    dial(host('good:1'))
    settles[0].resolve()
    dial(host('bad:2'))
    settles[1].reject()
    await flush()

    expect(() => dial(host('bad:2'))).toThrow(/refused a handshake/)
    // The skipped dial never reached the browser.
    expect(opened).toEqual([host('good:1'), host('bad:2')])
  })

  it('records nothing when no host has connected recently', async () => {
    // Offline: every handshake fails, and none of them says anything about the host.
    dial(host('bad:2'))
    settles[0].reject()
    await flush()

    dial(host('bad:2'))
    expect(opened).toEqual([host('bad:2'), host('bad:2')])
  })

  it('dials a recorded host again once its entry has expired', async () => {
    localStorage.setItem(
      'pin-refused-hosts',
      JSON.stringify({ 'old:3': Date.now() - 1 }),
    )
    dial(host('old:3'))
    expect(opened).toEqual([host('old:3')])
  })

  it('leaves non-Sia WebTransport alone', async () => {
    localStorage.setItem(
      'pin-refused-hosts',
      JSON.stringify({ 'relay:4': Date.now() + 60_000 }),
    )
    dial('https://relay:4/other')
    expect(opened).toEqual(['https://relay:4/other'])
  })
})
