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
  it('is a row per channel it knows, with the words and the files it names on Sia', () => {
    const [row, ...rest] = publishingEntries(
      [
        {
          id: 'p1',
          channelIDs: ['mine', 'unknown'],
          body: 'hello',
          files: [{ from: 'held', ...held }],
          publishedAt: AT,
          uploaded: false,
        },
      ],
      { mine: MINE },
    )
    expect(rest).toEqual([])
    expect(row.channel).toBe(MINE)
    expect(row.publishing).toBe(true)
    expect(row.item).toMatchObject({
      summary: 'hello',
      publishedAt: AT,
      attachments: [held],
    })
    expect(row.item.attachments?.[0]).not.toHaveProperty('from')
  })

  it('is no row while a picked file is still to upload, then shows what the upload made', () => {
    const picked = { ...held, url: 'sia://picked', objectID: 'picked' }
    const publish = {
      id: 'p1',
      channelIDs: ['mine'],
      body: 'hello',
      files: [{ from: 'staged' as const }, { from: 'held' as const, ...held }],
      publishedAt: AT,
    }
    expect(
      publishingEntries([{ ...publish, uploaded: false }], { mine: MINE }),
    ).toEqual([])
    const [row] = publishingEntries(
      [{ ...publish, uploaded: true, attachments: [picked, held] }],
      { mine: MINE },
    )
    expect(row.item.attachments).toEqual([picked, held])
  })
})

describe('withPublishing', () => {
  const row = publishingEntries(
    [
      {
        id: 'p1',
        channelIDs: ['mine'],
        body: 'hi',
        publishedAt: AT,
        uploaded: false,
      },
    ],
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
