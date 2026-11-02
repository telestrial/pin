// What every page in an e2e test did, kept whether or not the test passes.
//
// These specs run against real Sia and real Mainline, so a red run is usually a question
// of WHERE the time went — a host that would not connect, a restore retrying, a relay
// that never answered — and the assertion that times out cannot say which. So every page
// signed in through `signInAccount` records, from the moment it opens:
//
//   - every console message, at every level. The engine logs its own `curator …` and
//     `pin dht:` lines at info, and the app's warnings name failed reads.
//   - uncaught page errors.
//   - every HTTP response from anywhere but the app's own assets (the indexer, the
//     relays), with its status and duration, and every request that failed outright.
//   - WebSockets (the iroh relay) opening, closing and erroring.
//   - WebTransport sessions, which is how the Sia SDK reaches hosts. Playwright's network
//     events do not see them, so they come from the Chrome DevTools Protocol: created,
//     connected, closed. A session closed without ever connecting is a host that did not
//     answer.
//
// One log file per account goes into the test's output directory and onto the report.
// At the end of every test a short summary prints per account, and on a failure the
// last notable lines print too. `E2E_DEBUG=1` additionally echoes the notable lines live.

import {
  test as base,
  type Page,
  type Request,
  type TestInfo,
} from '@playwright/test'
import {
  createWriteStream,
  existsSync,
  mkdirSync,
  readFileSync,
  type WriteStream,
  writeFileSync,
} from 'node:fs'
import { join } from 'node:path'

// The app's own origin. Asset requests to it are not interesting; everything else is.
const APP_HOST = '127.0.0.1:4173'

// How many notable lines to keep for the failure tail.
const TAIL = 40

// Console lines worth counting by name, so a summary says how often each happened.
const PATTERNS: [string, RegExp][] = [
  ['WebTransport session limit', /Too many pending WebTransport/i],
  ['QUIC timeout', /IDLE_TIMEOUT|QUIC_/],
  ['restore retry', /doc restore: snapshot not read/],
  ['refused host recorded', /refused hosts: recorded/],
  ['refused host skipped', /refused hosts: skipped/],
]

// The hosts the app recorded as refusing a WebTransport handshake (src/lib/refusedHosts.ts),
// carried from one test to the next the way a returning user's browser profile carries
// them. Every test opens fresh browser contexts, so without this each would start with an
// empty list and the tier would only ever measure a first visit. Gitignored.
export const REFUSED_HOSTS_FILE = join(import.meta.dirname, '.refused-hosts.json')
// Matches the app's own expiry for a recorded host.
const REFUSED_TTL_MS = 6 * 60 * 60 * 1000
const recordedHosts = new Map<string, number>()

/** The carried list, without expired entries, as the app stores it. */
export function refusedHostsToSeed(): Record<string, number> {
  if (!existsSync(REFUSED_HOSTS_FILE)) return {}
  try {
    const all = JSON.parse(readFileSync(REFUSED_HOSTS_FILE, 'utf8')) as Record<
      string,
      number
    >
    const now = Date.now()
    return Object.fromEntries(Object.entries(all).filter(([, t]) => t > now))
  } catch {
    return {}
  }
}

function saveRecordedHosts() {
  if (recordedHosts.size === 0) return
  const merged = { ...refusedHostsToSeed(), ...Object.fromEntries(recordedHosts) }
  writeFileSync(REFUSED_HOSTS_FILE, JSON.stringify(merged, null, 1))
  recordedHosts.clear()
}

// Console lines that go in the notable tail whatever their level.
const NOTABLE = /doc restore|curator |pin dht:|failed|error/i

type Transport = { host: string; connected: boolean; closed: boolean }

type PageLog = {
  label: string
  path: string
  stream: WriteStream
  start: number
  consoleByType: Map<string, number>
  patterns: Map<string, number>
  pageErrors: number
  transports: Map<string, Transport>
  responses: number
  badResponses: Map<string, number>
  failedRequests: Map<string, number>
  sockets: { opened: number; closed: number; errors: number }
  tail: string[]
}

const logs = new WeakMap<TestInfo, PageLog[]>()

// Requests that got a response. The wasm fetch aborts a request once its body is read,
// and Chrome reports that as a failure after the response; those are not failures.
const answered = new WeakSet<Request>()

function bump(map: Map<string, number>, key: string) {
  map.set(key, (map.get(key) ?? 0) + 1)
}

function hostOf(url: string): string {
  try {
    return new URL(url).host
  } catch {
    return url
  }
}

function line(log: PageLog, text: string, notable: boolean) {
  const at = ((Date.now() - log.start) / 1000).toFixed(3).padStart(8)
  const out = `+${at}s ${text}`
  log.stream.write(`${out}\n`)
  if (!notable) return
  log.tail.push(out)
  if (log.tail.length > TAIL) log.tail.shift()
  if (process.env.E2E_DEBUG) console.log(`[${log.label}] ${out}`)
}

function durationMs(request: Request): string {
  const t = request.timing()
  return t.responseEnd >= 0 ? `${Math.round(t.responseEnd)}ms` : '?'
}

// Start recording a page. Called by `signInAccount` for every page it opens.
export async function recordPage(page: Page, label: string): Promise<void> {
  const info = base.info()
  const pages = logs.get(info) ?? []
  logs.set(info, pages)
  const taken = pages.filter((p) => p.label.startsWith(label)).length
  const name = taken ? `${label}-${taken + 1}` : label

  mkdirSync(info.outputDir, { recursive: true })
  const path = info.outputPath(`${name}.log`)
  const log: PageLog = {
    label: name,
    path,
    stream: createWriteStream(path),
    start: Date.now(),
    consoleByType: new Map(),
    patterns: new Map(),
    pageErrors: 0,
    transports: new Map(),
    responses: 0,
    badResponses: new Map(),
    failedRequests: new Map(),
    sockets: { opened: 0, closed: 0, errors: 0 },
    tail: [],
  }
  pages.push(log)

  page.on('console', (m) => {
    const type = m.type()
    const text = m.text()
    bump(log.consoleByType, type)
    for (const [key, re] of PATTERNS) if (re.test(text)) bump(log.patterns, key)
    const recorded = /^refused hosts: recorded (\S+)/.exec(text)
    if (recorded) recordedHosts.set(recorded[1], Date.now() + REFUSED_TTL_MS)
    const notable = type === 'error' || type === 'warning' || NOTABLE.test(text)
    line(log, `console.${type} ${text}`, notable)
  })
  page.on('pageerror', (e) => {
    log.pageErrors += 1
    line(log, `pageerror ${e.stack ?? e.message}`, true)
  })
  page.on('response', (r) => {
    const host = hostOf(r.url())
    if (host === APP_HOST) return
    answered.add(r.request())
    log.responses += 1
    const status = r.status()
    const bad = status >= 400
    if (bad) bump(log.badResponses, `${host} ${status}`)
    line(
      log,
      `http ${status} ${r.request().method()} ${r.url()} ${durationMs(r.request())}`,
      bad,
    )
  })
  page.on('requestfailed', (r) => {
    if (answered.has(r)) return
    const host = hostOf(r.url())
    bump(log.failedRequests, host)
    line(
      log,
      `http FAILED ${r.method()} ${r.url()} — ${r.failure()?.errorText ?? '?'}`,
      true,
    )
  })
  page.on('websocket', (ws) => {
    log.sockets.opened += 1
    line(log, `ws open ${ws.url()}`, false)
    ws.on('socketerror', (e) => {
      log.sockets.errors += 1
      line(log, `ws error ${ws.url()} — ${e}`, true)
    })
    ws.on('close', () => {
      log.sockets.closed += 1
      line(log, `ws close ${ws.url()}`, true)
    })
  })

  // WebTransport is only visible over CDP, which only Chromium speaks. A browser
  // without it records everything else.
  try {
    const cdp = await page.context().newCDPSession(page)
    await cdp.send('Network.enable')
    cdp.on('Network.webTransportCreated', (e) => {
      const host = hostOf(e.url)
      log.transports.set(e.transportId, { host, connected: false, closed: false })
      line(log, `wt created ${e.transportId} ${e.url}`, false)
    })
    cdp.on('Network.webTransportConnectionEstablished', (e) => {
      const t = log.transports.get(e.transportId)
      if (t) t.connected = true
      line(log, `wt connected ${e.transportId} ${t?.host ?? '?'}`, false)
    })
    cdp.on('Network.webTransportClosed', (e) => {
      const t = log.transports.get(e.transportId)
      if (t) t.closed = true
      const how = t?.connected ? 'closed' : 'closed WITHOUT CONNECTING'
      line(log, `wt ${how} ${e.transportId} ${t?.host ?? '?'}`, !t?.connected)
    })
  } catch (e) {
    line(log, `no CDP session, WebTransport not recorded: ${e}`, true)
  }
}

function top(map: Map<string, number>, n = 5): string {
  return [...map]
    .sort((a, b) => b[1] - a[1])
    .slice(0, n)
    .map(([k, v]) => `${k} ×${v}`)
    .join(', ')
}

function summary(log: PageLog): string[] {
  const out: string[] = []
  const consoleTotal = [...log.consoleByType.values()].reduce((a, b) => a + b, 0)
  out.push(
    `console: ${consoleTotal} lines (${top(log.consoleByType, 10) || 'none'}); page errors ${log.pageErrors}`,
  )
  if (log.patterns.size) out.push(`  counted: ${top(log.patterns, 10)}`)

  const ts = [...log.transports.values()]
  const connected = ts.filter((t) => t.connected).length
  const neverConnected = ts.filter((t) => t.closed && !t.connected)
  const pending = ts.filter((t) => !t.closed && !t.connected).length
  const hosts = new Set(ts.map((t) => t.host)).size
  const failedByHost = new Map<string, number>()
  for (const t of neverConnected) bump(failedByHost, t.host)
  out.push(
    `webtransport (Sia hosts): ${ts.length} opened to ${hosts} hosts, ${connected} connected, ${neverConnected.length} closed without connecting, ${pending} still pending`,
  )
  if (failedByHost.size) out.push(`  never connected: ${top(failedByHost)}`)

  out.push(
    `http: ${log.responses} responses outside the app, ${[...log.badResponses.values()].reduce((a, b) => a + b, 0)} ≥ 400, ${[...log.failedRequests.values()].reduce((a, b) => a + b, 0)} failed`,
  )
  if (log.badResponses.size) out.push(`  ≥ 400: ${top(log.badResponses)}`)
  if (log.failedRequests.size) out.push(`  failed: ${top(log.failedRequests)}`)
  out.push(
    `websockets: ${log.sockets.opened} opened, ${log.sockets.closed} closed, ${log.sockets.errors} errors`,
  )
  return out
}

export const test = base.extend<{ diagnostics: void }>({
  diagnostics: [
    async ({}, use, info) => {
      await use()
      saveRecordedHosts()
      const pages = logs.get(info) ?? []
      const failed = info.status !== info.expectedStatus
      for (const log of pages) {
        await new Promise<void>((resolve) => log.stream.end(resolve))
        await info.attach(`${log.label}.log`, {
          path: log.path,
          contentType: 'text/plain',
        })
        console.log(`\n[${log.label}] ${log.path}`)
        for (const s of summary(log)) console.log(`[${log.label}] ${s}`)
        if (failed && log.tail.length) {
          console.log(`[${log.label}] last ${log.tail.length} notable lines:`)
          for (const t of log.tail) console.log(`[${log.label}]   ${t}`)
        }
      }
    },
    { auto: true },
  ],
})
