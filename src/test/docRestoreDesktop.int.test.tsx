// Which platform restores its doc, and on what evidence.
//
// This hook reported ready under Tauri without reading anything, on the reasoning that a
// persistent store needs no restoring. That holds for a store that has been POPULATED,
// and a durable store is not a populated one — a fresh install, or a second identity on
// an existing install, opens a redb that is empty, because the namespace derives from the
// AppKey. Ready over an empty doc releases `identity`, `snapshot` and `engagement`, and
// they do to the durable copy what a tab did to it before any of this existed: publish a
// directory with no endorsements in it, and mirror the empty doc over the snapshot.
//
// So the evidence is the doc's restored marker rather than the platform. These tests are
// about which of the two is consulted, which is why they assert on whether the snapshot
// was read at all.

import { renderHook } from '@testing-library/react'
import { act } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { hydrated, settled, marked, docState, tauri, outcome } = vi.hoisted(
  () => ({
    hydrated: [] as string[],
    settled: [] as string[],
    // Each time the hook told the Curator the doc is restored.
    marked: [] as string[],
    // What the durable doc holds when the restore runs. `undefined` stands for the empty
    // store a fresh install opens.
    docState: { marker: undefined as Uint8Array | undefined },
    tauri: { value: false },
    // What the restore reports. `core` stands for the first object having been put back.
    outcome: {
      value: { kind: 'restored', records: 3 } as
        | { kind: 'restored'; records: number }
        | { kind: 'unknown'; error: string; core: boolean }
        | { kind: 'outdated'; error: string },
    },
  }),
)

vi.mock('../lib/docs', () => ({
  openDocs: async () => 'namespace-id',
  getRecord: async (collection: string, rkey: string) =>
    collection === 'restored' && rkey === 'self' ? docState.marker : undefined,
}))
vi.mock('../lib/api', () => ({
  call: async (command: { verb: string }) => {
    marked.push(command.verb)
    return { ok: null }
  },
}))

vi.mock('../lib/docsMirror', () => ({
  hydrateFromSia: async (
    _client: unknown,
    _key: unknown,
    onCore?: () => void,
  ) => {
    hydrated.push('read')
    const o = outcome.value
    if (o.kind === 'restored' || (o.kind === 'unknown' && o.core)) onCore?.()
    return o
  },
}))

vi.mock('../lib/openExternal', () => ({
  inTauri: () => tauri.value,
}))

vi.mock('../lib/withdrawn', () => ({
  settleWithdrawals: async () => {
    settled.push('settled')
  },
}))

import { useDocRestore } from '../lib/hooks/useDocRestore'
import { useAuthStore } from '../stores/auth'
import { useCuratorStore } from '../stores/curator'
import { createFakeApp, resetAllStores } from './setupFakeApp'

// Enough microtask turns to get past the awaits inside the effect.
const settle = async () => {
  await act(async () => {
    for (let i = 0; i < 10; i++) await Promise.resolve()
  })
}

describe('integration: the doc restore across platforms', () => {
  beforeEach(() => {
    resetAllStores()
    hydrated.length = 0
    settled.length = 0
    marked.length = 0
    docState.marker = undefined
    tauri.value = false
    outcome.value = { kind: 'restored', records: 3 }
    const account = createFakeApp().createAccount({
      did: 'did:plc:alice',
      handle: 'alice.test',
    })
    useAuthStore.setState({
      client: account.client,
      storedKeyHex: 'a1'.repeat(32),
    })
    useCuratorStore
      .getState()
      .set({ docRestore: 'pending', indexRestore: 'pending' })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('reads the snapshot on desktop when the durable doc is not marked restored', async () => {
    // THE REGRESSION. A fresh install of an existing identity, or a second identity on
    // an existing one: the store is durable and empty at once. Reporting ready here is
    // what lets the publishing loops overwrite the durable copy with nothing.
    tauri.value = true
    docState.marker = undefined

    renderHook(() => useDocRestore())
    await settle()

    expect(hydrated).toEqual(['read'])
    expect(marked, 'core back, so the doc is marked').toEqual(['mark-restored'])
    expect(useCuratorStore.getState().docRestore).toBe('ready')
    expect(useCuratorStore.getState().indexRestore).toBe('ready')
  })

  it('reports core back and the index unread when a chunk will not read', async () => {
    // The first object holds all of core, so the loops that wait on core may start; the
    // snapshot loop waits on the index too, since mirroring now would publish a doc
    // missing the chunk that would not read.
    outcome.value = { kind: 'unknown', error: 'chunk down', core: true }

    renderHook(() => useDocRestore())
    await settle()

    expect(useCuratorStore.getState().docRestore).toBe('ready')
    expect(useCuratorStore.getState().indexRestore).toBe('unknown')
  })

  it('reports both unread when the first object will not read', async () => {
    outcome.value = { kind: 'unknown', error: 'host down', core: false }

    renderHook(() => useDocRestore())
    await settle()

    expect(marked, 'nothing put back, so nothing marked').toEqual([])
    expect(useCuratorStore.getState().docRestore).toBe('unknown')
    expect(useCuratorStore.getState().indexRestore).toBe('unknown')
  })

  it('holds the loops and stops retrying on a snapshot in an older format', async () => {
    // No retry reads an outdated snapshot, so retrying is a spinner with no end. And it
    // is not ready either: ready releases the loops to publish an empty doc as this
    // identity's state.
    vi.useFakeTimers({ toFake: ['setTimeout'] })
    outcome.value = { kind: 'outdated', error: 'not a snapshot first object' }

    renderHook(() => useDocRestore())
    await settle()
    await act(async () => {
      vi.advanceTimersByTime(120_000)
    })
    await settle()

    expect(hydrated).toEqual(['read'])
    expect(useCuratorStore.getState().docRestore).toBe('outdated')
    expect(useCuratorStore.getState().indexRestore).toBe('pending')
  })

  it('retries an unreadable snapshot under the same clock', async () => {
    // The other half of the test above: with the same timers, an unknown read IS
    // retried, so the outdated case not retrying is the hook's choice and not a clock
    // that never ran.
    vi.useFakeTimers({ toFake: ['setTimeout'] })
    outcome.value = { kind: 'unknown', error: 'host down', core: false }

    renderHook(() => useDocRestore())
    await settle()
    await act(async () => {
      vi.advanceTimersByTime(120_000)
    })
    await settle()

    expect(hydrated.length).toBeGreaterThan(1)
  })

  it('leaves the snapshot alone on desktop when the doc is already populated', async () => {
    // The ordinary desktop boot, and why the platform check was there to begin with:
    // re-reading the snapshot into a doc that already holds it would churn the very
    // records the snapshot loop fingerprints.
    tauri.value = true
    docState.marker = new Uint8Array([1, 2, 3])

    renderHook(() => useDocRestore())
    await settle()

    expect(hydrated).toEqual([])
    expect(marked).toEqual([])
    expect(useCuratorStore.getState().docRestore).toBe('ready')
    expect(useCuratorStore.getState().indexRestore).toBe('ready')
  })

  it('settles the withdrawal ledger on the desktop path that reads nothing', async () => {
    // `hydrateFromSia` forgets a withdrawal the snapshot has caught up with, so the path
    // that skips it has to do that job itself — otherwise a ledger entry outlives the
    // record it was protecting and is never cleared.
    tauri.value = true
    docState.marker = new Uint8Array([1, 2, 3])

    renderHook(() => useDocRestore())
    await settle()

    expect(settled).toEqual(['settled'])
  })

  it('reads the snapshot on web whatever the doc holds', async () => {
    // A tab's MemStore is fresh every session, so whatever it answers says nothing about
    // what the snapshot holds — the web path must not inherit the desktop shortcut.
    tauri.value = false
    docState.marker = new Uint8Array([1, 2, 3])

    renderHook(() => useDocRestore())
    await settle()

    expect(hydrated).toEqual(['read'])
  })
})
