import { describe, expect, it } from 'vitest'
import type { FeedEntry } from '../core/feed'
import { opened } from './openedView'

const entry: FeedEntry = {
  item: {
    id: 'item-1',
    itemURL: 'sia://post',
    type: 'text',
    title: '',
    summary: 'hello',
    publishedAt: '2026-10-01T00:00:00.000Z',
    mimeType: 'text/plain',
    byteSize: 5,
  },
  channel: {
    authorHandle: '',
    authorDidDht: 'did:dht:host',
    channelID: 'hostchannel00001',
    name: 'Host',
  },
}

describe('opened', () => {
  it('opens a post row at the post', () => {
    const back = { kind: 'idle' } as const
    expect(opened(entry, back)).toEqual({
      kind: 'reading',
      entry,
      returnTo: back,
    })
  })

  it('opens a comment row at the comment, with everything the row carried', () => {
    // Facets especially: without them every mention in the comment renders as plain text.
    const facets = [
      {
        index: { byteStart: 0, byteEnd: 2 },
        features: [
          { $type: 'pin.mention' as const, did: 'did:dht:b', handle: 'b' },
        ],
      },
    ]
    const view = opened(
      {
        ...entry,
        comment: {
          actor: 'did:dht:a',
          createdAt: '2026-10-02T00:00:00.000Z',
          sig: 'sig-a',
          body: '@b look',
          facets,
        },
      },
      { kind: 'idle' },
    )
    expect(view.kind).toBe('reading-comment')
    if (view.kind !== 'reading-comment') return
    expect(view.comment).toMatchObject({
      kind: 'comment',
      actor: 'did:dht:a',
      body: '@b look',
      facets,
    })
    expect(view.post).toEqual({
      channelID: entry.channel.channelID,
      publishedAt: entry.item.publishedAt,
    })
  })
})
