import { describe, expect, it } from 'vitest'
import { type FeedEntry, feedTimeOf } from './feed'
import { postKey, viewFeed } from './feedView'
import type { Moderation } from './moderation'

const ALICE = 'did:dht:alice'
const BOB = 'did:dht:bob'

const NONE: Moderation = { blocked: {}, mutedPeople: [], mutedChannels: [] }

function post(publishedAt: string, author = ALICE, channelID = 'a'): FeedEntry {
  return {
    item: {
      id: `id-${publishedAt}`,
      itemURL: `sia://${publishedAt}`,
      type: 'text',
      title: '',
      summary: 'a post',
      publishedAt,
      mimeType: 'text/markdown',
      byteSize: 6,
    },
    channel: { authorHandle: '', authorDidDht: author, channelID, name: 'x' },
  }
}

/** `post` circulated at `at` by BOB's channel `b`. */
function reposted(publishedAt: string, at: string, author = ALICE): FeedEntry {
  return {
    ...post(publishedAt, author),
    repost: {
      channel: {
        authorHandle: '',
        authorDidDht: BOB,
        channelID: 'b',
        name: 'y',
      },
      at,
    },
  }
}

const times = (entries: FeedEntry[]) => entries.map(feedTimeOf)

describe('viewFeed', () => {
  const entries = [
    post('2026-05-01T00:00:00.000Z'),
    post('2026-05-05T00:00:00.000Z'),
    post('2026-05-03T00:00:00.000Z'),
  ]

  it('orders newest first', () => {
    expect(
      times(
        viewFeed(entries, NONE, {
          order: 'newest',
          hideMuted: false,
          deleting: new Set(),
        }),
      ),
    ).toEqual([
      '2026-05-05T00:00:00.000Z',
      '2026-05-03T00:00:00.000Z',
      '2026-05-01T00:00:00.000Z',
    ])
  })

  it('orders oldest first', () => {
    expect(
      times(
        viewFeed(entries, NONE, {
          order: 'oldest',
          hideMuted: false,
          deleting: new Set(),
        }),
      ),
    ).toEqual([
      '2026-05-01T00:00:00.000Z',
      '2026-05-03T00:00:00.000Z',
      '2026-05-05T00:00:00.000Z',
    ])
  })

  it('places a circulated post when it was circulated', () => {
    const view = viewFeed(
      [
        ...entries,
        reposted('2025-01-01T00:00:00.000Z', '2026-05-04T00:00:00.000Z'),
      ],
      NONE,
      { order: 'newest', hideMuted: false, deleting: new Set() },
    )
    expect(times(view)).toEqual([
      '2026-05-05T00:00:00.000Z',
      '2026-05-04T00:00:00.000Z',
      '2026-05-03T00:00:00.000Z',
      '2026-05-01T00:00:00.000Z',
    ])
  })

  it('keeps the newest under a limit, whichever way it is read', () => {
    // A cap that trimmed by display order would show a profile frozen at its author's
    // first posts when read oldest first.
    expect(
      times(
        viewFeed(entries, NONE, {
          order: 'newest',
          hideMuted: false,
          deleting: new Set(),
          limit: 2,
        }),
      ),
    ).toEqual(['2026-05-05T00:00:00.000Z', '2026-05-03T00:00:00.000Z'])
    expect(
      times(
        viewFeed(entries, NONE, {
          order: 'oldest',
          hideMuted: false,
          deleting: new Set(),
          limit: 2,
        }),
      ),
    ).toEqual(['2026-05-03T00:00:00.000Z', '2026-05-05T00:00:00.000Z'])
  })

  it('leaves out a post being deleted, and anything circulating it', () => {
    const doomed = '2026-05-03T00:00:00.000Z'
    expect(
      times(
        viewFeed(
          [...entries, reposted(doomed, '2026-05-06T00:00:00.000Z')],
          NONE,
          {
            order: 'newest',
            hideMuted: false,
            deleting: new Set([postKey('a', doomed)]),
          },
        ),
      ),
    ).toEqual(['2026-05-05T00:00:00.000Z', '2026-05-01T00:00:00.000Z'])
  })

  it('does not reorder or drop what it was handed', () => {
    const handed = [...entries]
    viewFeed(handed, NONE, {
      order: 'newest',
      hideMuted: true,
      deleting: new Set(),
      limit: 1,
    })
    expect(handed).toEqual(entries)
  })

  describe('hideMuted', () => {
    const muted: Moderation = { ...NONE, mutedPeople: [ALICE] }
    const mixed = [
      post('2026-05-01T00:00:00.000Z', ALICE),
      post('2026-05-02T00:00:00.000Z', BOB, 'b'),
      // Somebody unmuted circulating a muted person's post: a placeholder, never hidden.
      reposted('2026-05-03T00:00:00.000Z', '2026-05-04T00:00:00.000Z', ALICE),
    ]

    it('leaves out a muted voice where it is set — Home', () => {
      expect(
        times(
          viewFeed(mixed, muted, {
            order: 'newest',
            hideMuted: true,
            deleting: new Set(),
          }),
        ),
      ).toEqual(['2026-05-04T00:00:00.000Z', '2026-05-02T00:00:00.000Z'])
    })

    it('leaves out a blocked voice the same way', () => {
      const blocked: Moderation = { ...NONE, blocked: { [ALICE]: null } }
      expect(
        times(
          viewFeed(mixed, blocked, {
            order: 'newest',
            hideMuted: true,
            deleting: new Set(),
          }),
        ),
      ).toEqual(['2026-05-04T00:00:00.000Z', '2026-05-02T00:00:00.000Z'])
    })

    it('keeps a muted voice where it is not — a page you went to', () => {
      expect(
        viewFeed(mixed, muted, {
          order: 'newest',
          hideMuted: false,
          deleting: new Set(),
        }),
      ).toHaveLength(3)
    })

    it('keeps everything before the lists are read', () => {
      expect(
        viewFeed(mixed, null, {
          order: 'newest',
          hideMuted: true,
          deleting: new Set(),
        }),
      ).toHaveLength(3)
    })
  })
})
