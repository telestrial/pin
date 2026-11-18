// The Curator's API through the integration tier's fake: a command planned and a read
// answered by the Curator's own Rust rules over the fake doc, with the fake deciding
// nothing. What a later settings switch leans on to test the app above it.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { call, read } from '../lib/api'
import { openDocs } from '../lib/docs'
import { fakeDocStore } from './fakeModules'

const APP_KEY = '11'.repeat(32)

describe('integration: the Curator API over the fake doc', () => {
  beforeEach(async () => {
    fakeDocStore.clear()
    await openDocs(APP_KEY)
  })
  afterEach(() => fakeDocStore.clear())

  it('reads settings as not loaded until a command marks the doc restored', async () => {
    expect((await read({ read: 'settings' })).error?.kind).toBe('not-loaded')

    expect(await call({ verb: 'mark-restored' })).toEqual({ ok: null })
    expect(fakeDocStore.has('restored/self')).toBe(true)

    expect((await read({ read: 'settings' })).ok).toEqual({
      ownChannels: [],
      watches: [],
      followedChannels: [],
      followedPeople: [],
      profile: null,
      preferences: {},
      dismissedInvitations: [],
    })
  })

  it("runs a settings command by the Curator's rules, once", async () => {
    expect(
      (await call({ verb: 'follow-person', did: 'did:dht:p' })).error?.kind,
    ).toBe('not-loaded')
    await call({ verb: 'mark-restored' })

    await call({ verb: 'follow-person', did: 'did:dht:p' })
    const held = fakeDocStore.get('follow-person/did:dht:p')
    expect(held).toBeDefined()
    // Sent again, the same act: the record is not rewritten.
    await call({ verb: 'follow-person', did: 'did:dht:p' })
    expect(fakeDocStore.get('follow-person/did:dht:p')).toBe(held)

    const settings = (await read({ read: 'settings' })).ok
    expect(settings?.followedPeople.map((p) => p.did)).toEqual(['did:dht:p'])

    await call({ verb: 'unfollow-person', did: 'did:dht:p' })
    expect(fakeDocStore.has('follow-person/did:dht:p')).toBe(false)
  })

  it('answers a command it does not know as invalid, writing nothing', async () => {
    const answer = await call({ verb: 'no-such' } as never)
    expect(answer.error?.kind).toBe('invalid')
    expect(fakeDocStore.size).toBe(0)
  })
})
