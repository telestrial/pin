import { describe, expect, it } from 'vitest'
import type { FeedChannel, FeedEntry } from './feed'
import { publishingEntries, withPublishing } from './publishing'

const MINE: FeedChannel = {
  authorHandle: '',
  authorDidDht: 'did:dht:me',
  channelID: 'mine',
  name: 'Mine',
}
const AT = '2026-11-20T09:00:00.000Z'

const held = {
  url: 'sia://library',
  mimeType: 'audio/mpeg',
  filename: 'song.mp3',
  byteSize: 9,
  contentHash: 'hash-song',
  objectID: 'library',
}

describe('publishingEntries', () => {
  it('is a row per channel it knows, with the words, the files on Sia, and a count of the rest', () => {
    const [row, ...rest] = publishingEntries(
      [
        {
          id: 'p1',
          channelIDs: ['mine', 'unknown'],
          body: 'hello',
          files: [{ from: 'staged' }, { from: 'held', ...held }],
          publishedAt: AT,
        },
      ],
      { mine: MINE },
    )
    expect(rest).toEqual([])
    expect(row.channel).toBe(MINE)
    expect(row.publishing).toEqual({ uploading: 1 })
    expect(row.item).toMatchObject({
      summary: 'hello',
      publishedAt: AT,
      attachments: [held],
    })
    expect(row.item.attachments?.[0]).not.toHaveProperty('from')
  })
})

describe('withPublishing', () => {
  const row = publishingEntries(
    [{ id: 'p1', channelIDs: ['mine'], body: 'hi', publishedAt: AT }],
    { mine: MINE },
  )
  const posted = (channelID: string, publishedAt: string): FeedEntry => ({
    item: { ...row[0].item, id: 'real', publishedAt },
    channel: { ...MINE, channelID },
  })

  it('adds a post its channel does not hold yet', () => {
    expect(withPublishing([], row)).toEqual(row)
  })

  it('drops it once its channel holds the post', () => {
    const real = posted('mine', AT)
    expect(withPublishing([real], row)).toEqual([real])
  })

  it('keeps it beside the same moment in another channel', () => {
    const elsewhere = posted('other', AT)
    expect(withPublishing([elsewhere], row)).toEqual([elsewhere, ...row])
  })
})
