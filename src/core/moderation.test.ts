import { describe, expect, it } from 'vitest'
import type { FeedEntry } from './feed'
import { entryVerdict, type Moderation, withPending } from './moderation'

const ALICE = 'did:dht:alice'
const BOB = 'did:dht:bob'
const CAROL = 'did:dht:carol'

const NONE: Moderation = { blocked: {}, mutedPeople: [], mutedChannels: [] }

function post(author: string, channelID: string): FeedEntry {
  return {
    item: {
      id: 'obj1',
      itemURL: 'sia://obj1',
      type: 'text',
      title: '',
      summary: 'a post',
      publishedAt: '2026-10-01T00:00:00.000Z',
      mimeType: 'text/markdown',
      byteSize: 6,
    },
    channel: { authorHandle: '', authorDidDht: author, channelID, name: 'x' },
  }
}

/** `by` reposting a post of `author`'s, from `by`'s channel `byChannel`. */
function repost(
  author: string,
  channelID: string,
  by: string,
  byChannel: string,
): FeedEntry {
  return {
    ...post(author, channelID),
    repost: {
      channel: {
        authorHandle: '',
        authorDidDht: by,
        channelID: byChannel,
        name: 'y',
      },
      at: '2026-10-02T00:00:00.000Z',
    },
  }
}

describe('entryVerdict', () => {
  it('shows everything before the lists have been read', () => {
    expect(entryVerdict(post(ALICE, 'a1'), null)).toBe('show')
  })

  it('hides a muted or blocked voice, by person or by channel', () => {
    expect(entryVerdict(post(ALICE, 'a1'), NONE)).toBe('show')
    expect(
      entryVerdict(post(ALICE, 'a1'), { ...NONE, mutedPeople: [ALICE] }),
    ).toBe('hide')
    expect(
      entryVerdict(post(ALICE, 'a1'), { ...NONE, blocked: { [ALICE]: null } }),
    ).toBe('hide')
    expect(
      entryVerdict(post(ALICE, 'a1'), { ...NONE, mutedChannels: ['a1'] }),
    ).toBe('hide')
    expect(
      entryVerdict(post(ALICE, 'a2'), { ...NONE, mutedChannels: ['a1'] }),
      'only the channel muted',
    ).toBe('show')
  })

  it("hides a muted voice's own reposts", () => {
    const e = repost(ALICE, 'a1', BOB, 'b1')
    expect(entryVerdict(e, { ...NONE, mutedPeople: [BOB] })).toBe('hide')
    expect(entryVerdict(e, { ...NONE, blocked: { [BOB]: null } })).toBe('hide')
    expect(entryVerdict(e, { ...NONE, mutedChannels: ['b1'] })).toBe('hide')
  })

  it('stands a placeholder in for something somebody else circulated', () => {
    const e = repost(ALICE, 'a1', BOB, 'b1')
    expect(entryVerdict(e, NONE)).toBe('show')
    expect(entryVerdict(e, { ...NONE, mutedPeople: [ALICE] })).toBe('muted')
    expect(entryVerdict(e, { ...NONE, mutedChannels: ['a1'] })).toBe('muted')
    expect(entryVerdict(e, { ...NONE, blocked: { [ALICE]: null } })).toBe(
      'blocked',
    )
    expect(
      entryVerdict(e, {
        ...NONE,
        mutedPeople: [ALICE],
        blocked: { [ALICE]: null },
      }),
      'a block outranks a mute',
    ).toBe('blocked')
  })

  it("judges a circulated comment by the comment's author", () => {
    const e: FeedEntry = {
      ...repost(ALICE, 'a1', BOB, 'b1'),
      comment: {
        actor: CAROL,
        createdAt: '2026-10-01T01:00:00.000Z',
        sig: 's',
      },
    }
    expect(entryVerdict(e, { ...NONE, blocked: { [CAROL]: null } })).toBe(
      'blocked',
    )
    expect(
      entryVerdict(e, { ...NONE, mutedPeople: [ALICE] }),
      "the post's author did not write what was circulated",
    ).toBe('show')
  })
})

describe('withPending', () => {
  const A = 'did:dht:alice'
  const B = 'did:dht:bob'
  const held: Moderation = {
    blocked: {
      [B]: {
        at: '2026-11-01T00:00:00.000Z',
        undo: {
          person: true,
          follows: [],
          likes: [],
          reposts: [],
          members: [],
          left: [],
        },
      },
    },
    mutedPeople: [],
    mutedChannels: [],
  }

  it('counts a pending block as blocked, with nothing known of what it took', () => {
    const m = withPending(held, [
      { verb: 'block', did: A, at: '2026-11-02T00:00:00.000Z' },
    ])
    expect(m.blocked[A]).toBeNull()
    expect(m.blocked[B]).toEqual(held.blocked[B])
  })

  it('keeps what a standing block took when it is blocked again', () => {
    const m = withPending(held, [
      { verb: 'block', did: B, at: '2026-11-02T00:00:00.000Z' },
    ])
    expect(m.blocked[B]).toEqual(held.blocked[B])
  })

  it('counts a pending unblock as lifted', () => {
    const m = withPending(held, [
      { verb: 'unblock', did: B, at: '2026-11-02T00:00:00.000Z' },
    ])
    expect(B in m.blocked).toBe(false)
  })

  it('applies them in the order they were made', () => {
    const blockedLast = withPending(held, [
      { verb: 'block', did: A, at: '2026-11-03T00:00:00.000Z' },
      { verb: 'unblock', did: A, at: '2026-11-02T00:00:00.000Z' },
    ])
    expect(A in blockedLast.blocked).toBe(true)
    const liftedLast = withPending(held, [
      { verb: 'block', did: A, at: '2026-11-02T00:00:00.000Z' },
      { verb: 'unblock', did: A, at: '2026-11-03T00:00:00.000Z' },
    ])
    expect(A in liftedLast.blocked).toBe(false)
  })

  it('leaves the lists alone for any other command', () => {
    const pending = [{ verb: 'delete-post', at: '2026-11-02T00:00:00.000Z' }]
    expect(withPending(held, pending)).toBe(held)
  })
})
