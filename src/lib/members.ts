// Who is in this identity's members-only channels, and which channels it is a member of.
//
// The Curator keeps both in the doc: a roster of seatings per channel the author owns, and a
// membership per channel this identity was invited to. Reading them is the `roster` and
// `memberships` reads; seating somebody and taking them out are the `invite` and
// `remove-member` commands (`pin_curator::api`), since inviting seals an invitation to the
// person and picks their leaf in the channel's member tree.

import { call, read } from './api'

/** One seating of one member, as the roster holds it. */
export type Seat = {
  id: string
  did: string
  encKey: string
  leaf: number
  addedAt: string
  removedAt?: string
}

/** One channel this identity was invited to: what climbing to its key needs. */
export type Membership = {
  channelKey: string
  author: string
  authorEncKey: string
  leaf: number
  seatId: string
}

/** Thrown when a person publishes no encryption key, so nothing can be sealed to them. */
export class NoEncryptionKey extends Error {
  constructor() {
    super(
      'They haven’t published an encryption key yet, so an invitation can’t be sealed to them.',
    )
  }
}

/** Seat `did` in one of this identity's members-only channels and seal their invitation, to
 *  the encryption key their directory publishes as the crawl holds it. A person already in
 *  is answered with the seating they have. */
export async function inviteMember(
  channelID: string,
  did: string,
): Promise<Seat> {
  const answer = await call({ verb: 'invite', channelID, did })
  if (answer.error) {
    if (
      answer.error.kind === 'not-found' &&
      answer.error.message.includes('no encryption key')
    )
      throw new NoEncryptionKey()
    throw new Error(answer.error.message)
  }
  return answer.ok as Seat
}

/** Take a person out of one of this identity's members-only channels. Answers with how
 *  many of their seatings were standing, which is zero when they were not in. */
export async function removeMember(
  channelID: string,
  did: string,
): Promise<number> {
  const answer = await call({ verb: 'remove-member', channelID, did })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as number
}

/** Every seating of one channel's roster, removed ones included. A seating that will not
 *  read is left out: this is a list for a screen, and the Curator is the one that has to
 *  refuse a partial roster. */
export async function readRoster(channelID: string): Promise<Seat[]> {
  const answer = await read({ read: 'roster', channelID })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as Seat[]
}

/** The members a roster currently seats: one per person, removed seatings left out. */
export function standingMembers(seats: Seat[]): Seat[] {
  const byDid = new Map<string, Seat>()
  for (const seat of seats) {
    if (seat.removedAt) continue
    if (!byDid.has(seat.did)) byDid.set(seat.did, seat)
  }
  return [...byDid.values()]
}

/** Every channel this identity holds a membership in, by channelID. */
export async function readMemberships(): Promise<
  { channelID: string; membership: Membership }[]
> {
  const answer = await read({ read: 'memberships' })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as { channelID: string; membership: Membership }[]
}
