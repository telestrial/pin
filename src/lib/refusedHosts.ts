// TEMPORARY: remember Sia hosts that refused a WebTransport handshake, and do not dial
// them again for a while.
//
// Chrome counts every failed WebTransport handshake against the page and, while any are
// counted, delays each new connection by 10 ms doubled per failure, up to a minute. Some
// hosts the indexer lists for upload refuse a browser's handshake outright, and a page
// meets enough of them that dials to healthy hosts take tens of seconds and an upload
// crawls. sia_storage 0.13.3 stops redialing a refusing address for five minutes, but
// only within one page, so every page load pays for the same hosts again.
//
// So this wraps the browser's `WebTransport`: a host whose handshake failed is recorded
// in localStorage, and a later dial to it throws in the constructor, before any session
// exists for Chrome to penalise. The SDK reads a constructor error as a refused dial and
// moves on to another host.
//
// Delete this file and its call in main.tsx once the indexer or the SDK keeps refusing
// hosts out of a browser's host list.

const KEY = 'pin-refused-hosts'
const RHP4_PATH = '/sia/rhp/v4'
// How long a host stays skipped. Provisional: long enough to cover a session's uploads,
// short enough that a host that gets fixed comes back the same day.
const TTL_MS = 6 * 60 * 60 * 1000
// Entries kept; the oldest go first.
const MAX_ENTRIES = 100
// A failure is recorded only when some other host connected this recently, so a device
// that is offline does not record every host it tries.
const PROVEN_MS = 60_000

type Entries = Record<string, number>

function load(): Entries {
  try {
    const parsed = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return parsed && typeof parsed === 'object' ? (parsed as Entries) : {}
  } catch {
    return {}
  }
}

function save(entries: Entries) {
  try {
    localStorage.setItem(KEY, JSON.stringify(entries))
  } catch {}
}

export function installRefusedHosts(): void {
  const Native = globalThis.WebTransport
  if (!Native) return

  let lastSuccess = 0

  const skipping = (host: string): boolean => {
    const entries = load()
    const until = entries[host]
    if (until === undefined) return false
    if (until > Date.now()) return true
    delete entries[host]
    save(entries)
    return false
  }

  const record = (host: string) => {
    const entries = load()
    entries[host] = Date.now() + TTL_MS
    const kept = Object.entries(entries)
      .sort((a, b) => b[1] - a[1])
      .slice(0, MAX_ENTRIES)
    save(Object.fromEntries(kept))
    console.info(`refused hosts: recorded ${host} (${kept.length} held)`)
  }

  class Guarded extends Native {
    constructor(url: string | URL, options?: WebTransportOptions) {
      const parsed = new URL(url)
      const sia = parsed.pathname === RHP4_PATH
      if (sia && skipping(parsed.host)) {
        console.info(`refused hosts: skipped ${parsed.host}`)
        throw new Error(`${parsed.host} refused a handshake recently`)
      }
      super(url, options)
      if (!sia) return
      this.ready.then(
        () => {
          lastSuccess = Date.now()
        },
        () => {
          if (Date.now() - lastSuccess < PROVEN_MS) record(parsed.host)
        },
      )
    }
  }

  globalThis.WebTransport = Guarded
}
