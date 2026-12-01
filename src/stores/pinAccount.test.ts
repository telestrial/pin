// The storage meter, as the screen holds it: the Curator's `account` read, and a read that
// fails keeps the reading before it rather than emptying the meter.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const { answers, read } = vi.hoisted(() => {
  const answers: unknown[] = []
  return { answers, read: vi.fn(async (_request: unknown) => answers.shift()) }
})
vi.mock('../lib/api', () => ({ read }))

import { usePinStore } from './pin'

const reading = (rawContentBytes: number) => ({
  pinnedData: 0,
  pinnedSize: 0,
  rawContentBytes,
  maxPinnedData: 50e9,
  remainingStorage: 0,
  fetchedAt: '2026-11-30T00:00:00Z',
})

describe('the storage meter', () => {
  beforeEach(() => {
    usePinStore.getState().reset()
    answers.length = 0
    read.mockClear()
  })

  it('holds what the account read answers', async () => {
    answers.push({ ok: reading(300) })
    await usePinStore.getState().refreshAccount()
    expect(read).toHaveBeenCalledWith({ read: 'account' })
    expect(usePinStore.getState().account?.rawContentBytes).toBe(300)
  })

  it('keeps the last reading when a read fails', async () => {
    answers.push({ ok: reading(300) })
    await usePinStore.getState().refreshAccount()
    answers.push({ error: { kind: 'failed', message: 'indexer down' } })
    await usePinStore.getState().refreshAccount()
    expect(usePinStore.getState().account?.rawContentBytes).toBe(300)
  })

  it('folds a burst of refreshes into one read after the one running', async () => {
    answers.push({ ok: reading(1) }, { ok: reading(2) })
    const first = usePinStore.getState().refreshAccount()
    usePinStore.getState().refreshAccount()
    usePinStore.getState().refreshAccount()
    await first
    await vi.waitFor(() =>
      expect(usePinStore.getState().account?.rawContentBytes).toBe(2),
    )
    expect(read).toHaveBeenCalledTimes(2)
  })
})
