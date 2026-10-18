// A follow or an unfollow moves the count on your own screen at once (John, 2026-10-18:
// "it should always be instant for you"), ahead of the follow record the Curator signs a
// pass later and of the author's next fold.

import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)

import {
  endorse_collection,
  follow_rkey,
  tally_collection,
  tally_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { useChannelFollowerCount } from '../lib/hooks/useFollowers'
import { useAuthStore } from '../stores/auth'
import { fakeDocStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const CHANNEL = 'chan1'
const AUTHOR = 'did:dht:author'
const ME = 'did:dht:me'
const MADE = '2026-10-18T10:00:00.000Z'
const FOLD = '2026-10-18T11:00:00.000Z'
const encode = (v: unknown) => new TextEncoder().encode(JSON.stringify(v))

/** The author's tally for the channel, as the Curator caches it. */
function tally(count: number, sampleActors: string[]) {
  fakeDocStore.set(
    `${tally_collection()}/${tally_rkey(CHANNEL, CHANNEL)}`,
    encode({ kinds: { follow: { count, sampleActors } }, updatedAt: FOLD }),
  )
}

/** This identity's follow record, as the Curator signs it from settings. */
function followRecord(createdAt: string) {
  fakeDocStore.set(
    `${endorse_collection()}/${follow_rkey(CHANNEL)}`,
    encode({ createdAt }),
  )
}

function following(yes: boolean) {
  useAuthStore.setState({
    follows: yes ? [{ didDht: AUTHOR, channelID: CHANNEL }] : [],
  })
}

const count = () =>
  renderHook(() =>
    useChannelFollowerCount(CHANNEL, undefined, AUTHOR, false, null),
  )

describe('integration: your own follow moves the count at once', () => {
  beforeEach(async () => {
    await ensureWasm()
    resetAllStores()
    fakeDocStore.clear()
    mountAs(createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me' }))
    useAuthStore.setState({ myDidDht: ME })
  })

  it('adds a follow on the press, before any record exists', async () => {
    tally(1, [AUTHOR])
    following(false)
    const { result } = count()
    await waitFor(() => expect(result.current).toBe(1))

    act(() => following(true))
    await waitFor(() => expect(result.current).toBe(2))
  })

  it('takes an unfollow off on the press, while the record is still held and the sample cannot name you', async () => {
    // Six followers: the sample is five and does not name this identity, so only the
    // withdrawal seen here says the count includes it.
    tally(6, ['did:dht:a', 'did:dht:b', 'did:dht:c', 'did:dht:d', 'did:dht:e'])
    followRecord(MADE)
    following(true)
    const { result } = count()
    await waitFor(() => expect(result.current).toBe(6))

    act(() => following(false))
    await waitFor(() => expect(result.current).toBe(5))
  })
})
