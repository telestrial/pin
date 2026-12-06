// Who a roster seats now: one standing seating per person. Reading the roster and writing
// seatings are the Curator's (`pin_curator::api`, the `roster` read and the `invite` and
// `remove-member` commands), tested there.

import { describe, expect, it } from 'vitest'
import { type Seat, standingMembers } from './members'

const seat = (id: string, did: string, removedAt?: string): Seat => ({
  id,
  did,
  encKey: 'k',
  leaf: 0,
  addedAt: '2026-10-01T00:00:00Z',
  ...(removedAt ? { removedAt } : {}),
})

describe('standingMembers', () => {
  it('seats each person once and leaves removed seatings out', () => {
    const roster = [
      seat('a', 'did:dht:bob', '2026-10-02T00:00:00Z'),
      seat('b', 'did:dht:bob'),
      seat('c', 'did:dht:carol'),
      seat('d', 'did:dht:dave', '2026-10-02T00:00:00Z'),
    ]
    expect(
      standingMembers(roster)
        .map((s) => s.did)
        .sort(),
    ).toEqual(['did:dht:bob', 'did:dht:carol'])
  })
})
