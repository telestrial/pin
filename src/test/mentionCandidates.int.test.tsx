// The picker's pool follows the Curator's index while a box is open.
//
// It used to be built once per session on the first `@` and cached, so somebody followed
// after that was never offered until a reload, however long you waited. Now a write to the
// index — the crawl reading somebody — or to settings reads the pool again.

import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { pool, reads } = vi.hoisted(() => ({
  pool: { people: [] as { did: string; handle: string }[] },
  reads: { count: 0, context: [] as string[][] },
}))

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/people', () => ({
  mentionCandidates: async (_appKeyHex: string, context: string[]) => {
    reads.count += 1
    reads.context.push(context)
    return pool.people
  },
}))

import { directory_collection } from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { putRecord } from '../lib/docs'
import { useMentionCandidates } from '../lib/hooks/useMentionCandidates'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

describe('integration: the mention pool follows the index', () => {
  beforeEach(async () => {
    await ensureWasm()
    resetAllStores()
    mountAs(createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me' }))
    pool.people = [{ did: 'did:dht:amy', handle: 'amy' }]
    reads.count = 0
    reads.context = []
  })

  it('reads nothing until a picker opens', async () => {
    renderHook(() => useMentionCandidates())
    await act(async () => {
      await putRecord(directory_collection(), 'did:dht:bea', new Uint8Array())
    })
    expect(reads.count).toBe(0)
  })

  it('offers somebody the crawl reads while the box is open', async () => {
    const { result } = renderHook(() => useMentionCandidates())
    act(() => result.current.ensureLoaded())
    await waitFor(() =>
      expect(result.current.candidates.map((p) => p.did)).toEqual([
        'did:dht:amy',
      ]),
    )

    // Following bea; the engagement pass reads her and writes her record.
    pool.people = [
      { did: 'did:dht:amy', handle: 'amy' },
      { did: 'did:dht:bea', handle: 'bea' },
    ]
    await act(async () => {
      await putRecord(directory_collection(), 'did:dht:bea', new Uint8Array())
    })
    await waitFor(() =>
      expect(result.current.candidates.map((p) => p.did)).toEqual([
        'did:dht:amy',
        'did:dht:bea',
      ]),
    )
  })

  it('ignores writes to anything else', async () => {
    const { result } = renderHook(() => useMentionCandidates())
    act(() => result.current.ensureLoaded())
    await waitFor(() => expect(reads.count).toBe(1))
    await act(async () => {
      await putRecord('tally', 'chan:abc', new Uint8Array())
      await new Promise((r) => setTimeout(r, 700))
    })
    expect(reads.count).toBe(1)
  })

  it('asks with the context, and again when the context moves', async () => {
    const { result, rerender } = renderHook(
      ({ context }) => useMentionCandidates(context),
      { initialProps: { context: ['did:dht:author'] } },
    )
    act(() => result.current.ensureLoaded())
    await waitFor(() => expect(reads.context).toEqual([['did:dht:author']]))
    rerender({ context: ['did:dht:author', 'did:dht:speaker'] })
    await waitFor(() =>
      expect(reads.context.at(-1)).toEqual([
        'did:dht:author',
        'did:dht:speaker',
      ]),
    )
  })
})
