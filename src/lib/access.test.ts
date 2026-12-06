// What asking and answering send: each act is a command naming the channel and the person,
// and nothing else — the Curator finds the key and signs (`pin_curator::api`, tested there).

import { beforeEach, describe, expect, it, vi } from 'vitest'

const sent = vi.hoisted(() => ({
  calls: [] as unknown[],
  reads: [] as unknown[],
  answer: { ok: {} } as { ok?: unknown; error?: { message: string } },
}))
vi.mock('./api', () => ({
  call: async (command: unknown) => {
    sent.calls.push(command)
    return sent.answer
  },
  read: async (request: unknown) => {
    sent.reads.push(request)
    return sent.answer
  },
}))

import {
  approveRequest,
  denyRequest,
  readMyRequest,
  readRequests,
  requestAccess,
} from './access'

const CH = 'chanchanchanchan'
const AUTHOR = 'did:dht:author'

describe('access', () => {
  beforeEach(() => {
    sent.calls.length = 0
    sent.reads.length = 0
    sent.answer = { ok: {} }
  })

  it('asks, withdraws, approves and denies by ids alone', async () => {
    await requestAccess(CH, AUTHOR, false)
    await requestAccess(CH, AUTHOR, true)
    await approveRequest(CH, 'did:dht:bob')
    await denyRequest(CH, 'did:dht:eve')
    expect(sent.calls).toEqual([
      { verb: 'request-access', channelID: CH, author: AUTHOR },
      { verb: 'withdraw-request', channelID: CH, author: AUTHOR },
      { verb: 'approve-request', channelID: CH, did: 'did:dht:bob' },
      { verb: 'deny-request', channelID: CH, did: 'did:dht:eve' },
    ])
  })

  it('reads its own request and who is waiting', async () => {
    await readMyRequest(CH)
    await readRequests()
    expect(sent.reads).toEqual([
      { read: 'my-request', channelID: CH },
      { read: 'requests' },
    ])
  })

  it('throws what the Curator refused', async () => {
    sent.answer = { error: { message: 'no key held for chanchanchanchan' } }
    await expect(requestAccess(CH, AUTHOR, false)).rejects.toThrow(
      'no key held',
    )
    await expect(readRequests()).rejects.toThrow('no key held')
  })
})
