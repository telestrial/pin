// The reader that keeps the screen's pending list current from the Curator: reads land in
// any order and only the newest is shown, and a command that finished is reported even
// when no answer ever showed it — that report is what re-reads the storage meter.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const { pendingReads, read, emit, handlers } = vi.hoisted(() => {
  // Each read waits until the test answers it, so the order reads land in is the test's.
  const pendingReads: Array<(commands: unknown[]) => void> = []
  const handlers = new Set<(c: { collection: string; rkey: string }) => void>()
  return {
    pendingReads,
    read: vi.fn(
      () =>
        new Promise((resolve) => {
          pendingReads.push((commands) => resolve({ ok: commands }))
        }),
    ),
    emit: (rkey: string) => {
      for (const h of handlers) h({ collection: 'pending', rkey })
    },
    handlers,
  }
})
vi.mock('../api', () => ({
  read,
  readCollections: async () => ['pending'],
  pendingProgress: async () => ({}),
}))
vi.mock('../docs', () => ({
  openDocs: async () => {},
  subscribeDocChanges: (
    h: (c: { collection: string; rkey: string }) => void,
  ) => {
    handlers.add(h)
    return () => handlers.delete(h)
  },
}))

import { usePendingStore } from '../../stores/pending'
import type { PendingCommand } from '../api'
import { keepPendingCurrent } from './usePending'

const command = (id: string) =>
  ({
    id,
    verb: 'delete-post',
    at: '2026-12-06T00:00:00Z',
  }) as unknown as PendingCommand

const ids = () => usePendingStore.getState().commands.map((c) => c.id)

/** Let the reader's own awaits run. */
const settle = () => new Promise((r) => setTimeout(r, 0))

describe('the pending reader', () => {
  beforeEach(() => {
    pendingReads.length = 0
    read.mockClear()
    usePendingStore.getState().apply([])
  })

  it('keeps a newer answer over an older read that lands after it', async () => {
    const stop = keepPendingCurrent('aa')
    await settle()
    // The first read (on start) and a second (a change) are both in flight.
    emit('c1;')
    await settle()
    expect(pendingReads).toHaveLength(2)
    // The later read answers first: the command has finished.
    pendingReads[1]([])
    await settle()
    expect(ids()).toEqual([])
    // The earlier read, which still saw it, lands last and must not put it back.
    pendingReads[0]([command('c1')])
    await settle()
    expect(ids()).toEqual([])
    stop()
  })

  it('keeps a press made after a read started', async () => {
    const stop = keepPendingCurrent('aa')
    await settle()
    const store = usePendingStore.getState()
    store.apply([...store.commands, command('mine')])
    pendingReads[0]([])
    await settle()
    expect(ids()).toEqual(['mine'])
    stop()
  })

  it('reports a command that finished between two reads', async () => {
    const onFinished = vi.fn()
    const stop = keepPendingCurrent('aa', onFinished)
    await settle()
    pendingReads[0]([])
    await settle()
    // Accepted and finished before any read saw it: only its record's events name it.
    emit('c1;')
    emit('c1;')
    await settle()
    for (const answer of pendingReads.slice(1)) answer([])
    await settle()
    expect(onFinished).toHaveBeenCalledTimes(1)
    stop()
  })

  it('reports a command an answer showed once it is gone, and nothing while it stays', async () => {
    const onFinished = vi.fn()
    const stop = keepPendingCurrent('aa', onFinished)
    await settle()
    pendingReads[0]([command('c1')])
    await settle()
    emit('c1;')
    await settle()
    pendingReads[1]([command('c1')])
    await settle()
    expect(onFinished).not.toHaveBeenCalled()
    emit('c1;')
    await settle()
    pendingReads[2]([])
    await settle()
    expect(onFinished).toHaveBeenCalledTimes(1)
    stop()
  })
})
