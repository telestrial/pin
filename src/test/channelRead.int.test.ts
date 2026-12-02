// The feed's reader, as the screen holds it: each channel is the Curator's `channel` read,
// and what it answers becomes either a manifest or an error the feed knows what to do with.
// What the Curator answers from, and when it reads the network, is Rust's
// (`pin_curator::read_channel`); this checks the screen's half.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const { answers, read } = vi.hoisted(() => {
  const answers: unknown[] = []
  return { answers, read: vi.fn(async (_request: unknown) => answers.shift()) }
})
vi.mock('../lib/api', () => ({ read }))

import { channel_read_errors } from '../../crates/pin-core/pkg/pin_core.js'
import {
  ChannelDeletedError,
  ChannelGoneError,
  ChannelKeyNotHeldError,
} from '../core/feed'
import { ensureWasm } from '../core/wasm'
import { makeCuratorChannelReader } from '../lib/channelLocator'

const MANIFEST =
  '{"version":1,"name":"Theirs","publishedAt":"2026-11-30T00:00:00.000Z","items":[]}'

const failed = (message: string) => ({ error: { kind: 'failed', message } })

describe('the feed reads each channel through the Curator', () => {
  beforeEach(() => {
    answers.length = 0
    read.mockClear()
  })

  it('asks for the channel by id, fresh only when asked', async () => {
    const reader = makeCuratorChannelReader()
    answers.push({ ok: MANIFEST }, { ok: MANIFEST })
    expect((await reader('did:dht:a', 'ch1', 'k')).name).toBe('Theirs')
    await reader('did:dht:a', 'ch1', 'k', true)
    expect(read.mock.calls.map(([r]) => r)).toEqual([
      { read: 'channel', channelID: 'ch1' },
      { read: 'channel', channelID: 'ch1', fresh: true },
    ])
  })

  it('turns what the Curator says went wrong into what the feed acts on', async () => {
    await ensureWasm()
    const [deleted, gone] = channel_read_errors()
    const reader = makeCuratorChannelReader()
    answers.push(
      failed(deleted),
      failed(`${gone}: sia://x`),
      failed('no content key held for epoch 2'),
      { error: { kind: 'not-found', message: 'ch1 is not yours' } },
    )
    await expect(reader('', 'ch1', '')).rejects.toBeInstanceOf(
      ChannelDeletedError,
    )
    await expect(reader('', 'ch1', '')).rejects.toBeInstanceOf(ChannelGoneError)
    await expect(reader('', 'ch1', '')).rejects.toBeInstanceOf(
      ChannelKeyNotHeldError,
    )
    const other = await reader('', 'ch1', '').catch((e) => e)
    expect(other).toBeInstanceOf(Error)
    expect(other).not.toBeInstanceOf(ChannelGoneError)
    expect(other.message).toBe('ch1 is not yours')
  })

  it('refuses a manifest of a version it does not read', async () => {
    answers.push({ ok: '{"version":2,"name":"Later","items":[]}' })
    await expect(makeCuratorChannelReader()('', 'ch1', '')).rejects.toThrow(
      /Unsupported channel manifest version/,
    )
  })
})
