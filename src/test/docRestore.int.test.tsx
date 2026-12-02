// Where the doc restore stands, as the screens see it.
//
// The restore is the Curator's (`pin_curator::restore`, whose own tests cover the ladder,
// what is put back and what holds the publishing loops). The frontend starts it and reads
// its status into the store: `docRestore` gates the reads that would show a doc not yet put
// back as empty, and `outdated` puts up the screen that offers a reset.

import { renderHook } from '@testing-library/react'
import { act } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { started, answers, reads } = vi.hoisted(() => ({
  started: [] as string[],
  // What each `restore` read answers, in turn; the last repeats.
  answers: [] as unknown[],
  reads: { count: 0 },
}))

vi.mock('../lib/docs', () => ({
  openDocs: async () => 'namespace-id',
  startRestoreLoop: async (appKeyHex: string) => {
    started.push(appKeyHex)
  },
}))
vi.mock('../lib/api', () => ({
  read: async (request: { read: string }) => {
    if (request.read !== 'restore')
      throw new Error(`unexpected ${request.read}`)
    const answer = answers[Math.min(reads.count, answers.length - 1)]
    reads.count += 1
    return answer
  },
}))

import { useDocRestore } from '../lib/hooks/useDocRestore'
import { useAuthStore } from '../stores/auth'
import { useCuratorStore } from '../stores/curator'
import { createFakeApp, resetAllStores } from './setupFakeApp'

const KEY = 'a1'.repeat(32)

const view = (core: string, index: string, lastError?: string) => ({
  ok: { core, index, ...(lastError && { lastError }) },
})

// Past the awaits inside the effect.
const flush = async () => {
  await act(async () => {
    for (let i = 0; i < 10; i++) await Promise.resolve()
  })
}

// One poll interval on.
const tick = async () => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })
  await flush()
}

describe('integration: the doc restore as the screens see it', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    resetAllStores()
    started.length = 0
    answers.length = 0
    reads.count = 0
    const account = createFakeApp().createAccount({
      did: 'did:plc:alice',
      handle: 'alice.test',
    })
    useAuthStore.setState({ client: account.client, storedKeyHex: KEY })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('starts the restore and follows it through core to the index', async () => {
    answers.push(
      view('pending', 'pending'),
      view('ready', 'pending'),
      view('ready', 'ready'),
    )
    renderHook(() => useDocRestore())

    await flush()
    expect(started).toEqual([KEY])
    expect(useCuratorStore.getState().docRestore).toBe('pending')
    await tick()
    expect(useCuratorStore.getState().docRestore).toBe('ready')
    expect(useCuratorStore.getState().indexRestore).toBe('pending')
    await tick()
    expect(useCuratorStore.getState().indexRestore).toBe('ready')

    // Settled, so it stops asking.
    const asked = reads.count
    await tick()
    await tick()
    expect(reads.count).toBe(asked)
  })

  it('keeps asking while the snapshot will not read, and shows why', async () => {
    answers.push(
      view('unknown', 'unknown', 'settings locator: nobody answered'),
    )
    renderHook(() => useDocRestore())

    await tick()
    await tick()
    const asked = reads.count
    await tick()
    expect(reads.count).toBeGreaterThan(asked)
    expect(useCuratorStore.getState().docRestore).toBe('unknown')
    expect(useCuratorStore.getState().lastError).toBe(
      'settings locator: nobody answered',
    )
  })

  it('stops at a snapshot in a format this version does not read', async () => {
    answers.push(view('outdated', 'pending', 'not a snapshot first object'))
    renderHook(() => useDocRestore())

    await tick()
    expect(useCuratorStore.getState().docRestore).toBe('outdated')
    const asked = reads.count
    await tick()
    await tick()
    expect(reads.count).toBe(asked)
  })

  it('waits for a Sia session before starting', async () => {
    useAuthStore.setState({ client: null })
    answers.push(view('ready', 'ready'))
    renderHook(() => useDocRestore())

    await tick()
    expect(started).toEqual([])
    expect(reads.count).toBe(0)
  })
})
