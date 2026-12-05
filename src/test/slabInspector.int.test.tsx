// The slab inspector lays out what the Curator's `slabs` read answers: every object the
// scope holds, grouped by slab, named by the label the Curator gave it (the labels
// themselves are the Curator's, tested in Rust).

import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

const { asked } = vi.hoisted(() => ({ asked: [] as unknown[] }))

vi.mock('../lib/api', () => ({
  read: async (request: unknown) => {
    asked.push(request)
    const slab = (key: string, length: number) => ({
      encryptionKey: key,
      minShards: 10,
      sectors: new Array(30).fill(null),
      offset: 0,
      length,
    })
    return {
      ok: [
        {
          id: 'post1',
          createdAt: '2026-12-01T00:00:00Z',
          metadata: '',
          slabs: [slab('k1', 100)],
          label: 'Mine · Hello',
        },
        {
          id: 'stray',
          createdAt: '2026-12-01T00:00:00Z',
          metadata: '',
          slabs: [slab('k1', 50)],
        },
      ],
    }
  },
}))

import { SlabInspector } from '../components/SlabInspector'
import { useAuthStore } from '../stores/auth'
import { createFakeWorld, FakeSiaClient } from './fakeSia'

describe('integration: the slab inspector', () => {
  afterEach(cleanup)

  it('shows each object by the label the Curator gave it', async () => {
    // The inspector only asks whether a session is connected.
    useAuthStore.setState({
      client: new FakeSiaClient('alice', createFakeWorld()),
    })
    render(<SlabInspector />)

    expect(await screen.findByText('Mine · Hello')).toBeTruthy()
    expect(screen.getByText('(unlabeled object)')).toBeTruthy()
    expect(asked).toEqual([{ read: 'slabs' }])
  })
})
