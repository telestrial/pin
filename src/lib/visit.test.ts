// What each visit asks the Curator. What it does with the request is the Curator's
// (`pin_curator::api::read_with`, and the visits' own tests); here, that a page landing
// counts as a look and a read for a screen not looking does not.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const { sent } = vi.hoisted(() => ({ sent: [] as unknown[] }))

vi.mock('./api', () => ({
  read: async (request: unknown) => {
    sent.push(request)
    return { ok: { kind: 'absent' } }
  },
}))

import {
  lookUpPerson,
  readChannelNow,
  visitChannel,
  visitPerson,
} from './visit'

describe('the visits', () => {
  beforeEach(() => {
    sent.length = 0
  })

  it('asks for somebody, as a look only when a page landed on them', async () => {
    await visitPerson('did:dht:a')
    await lookUpPerson('did:dht:a')
    expect(sent).toEqual([
      { read: 'person', did: 'did:dht:a', view: true },
      { read: 'person', did: 'did:dht:a', view: false },
    ])
  })

  it('asks for a channel by its key, as a view only when a page landed on it', async () => {
    await visitChannel('K', 'did:dht:a')
    await readChannelNow('K', 'did:dht:a')
    expect(sent).toEqual([
      {
        read: 'channel-by-key',
        channelKey: 'K',
        author: 'did:dht:a',
        view: true,
      },
      {
        read: 'channel-by-key',
        channelKey: 'K',
        author: 'did:dht:a',
        view: false,
      },
    ])
  })

  it('throws what the Curator refused', async () => {
    vi.doMock('./api', () => ({
      read: async () => ({
        error: { kind: 'failed', message: 'no Sia session here' },
      }),
    }))
    vi.resetModules()
    const { lookUpPerson } = await import('./visit')
    await expect(lookUpPerson('did:dht:a')).rejects.toThrow(
      'no Sia session here',
    )
    vi.doUnmock('./api')
  })
})
