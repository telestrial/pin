// What a block does to this identity's pin endorsements.
//
// A pin endorsement is derived from the pins held, by one reconciler, so that reconciler is
// where a block has to be honoured: deleting the record anywhere else would see it written
// straight back. It also means an unblock needs no record of the pins it took away — the
// same pass finds them no longer blocked and endorses them again.

import { cleanup, renderHook, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)

import type { ChannelManifest } from '../core/types'
import { usePinDocsMirror } from '../lib/hooks/usePinDocsMirror'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { type PinnedItemRef, usePinStore } from '../stores/pin'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const DAVE = 'did:dht:dave'
const CHANNEL = 'davechannel00001'
const POSTED = '2026-10-01T00:00:00.000Z'

const PIN: PinnedItemRef = {
  item: {
    id: 'obj1',
    itemURL: 'sia://obj1',
    type: 'text',
    title: '',
    summary: 'a post of dave’s',
    publishedAt: POSTED,
    mimeType: 'text/markdown',
    byteSize: 6,
    contentHash: 'bafkreidave',
  },
  channel: { authorHandle: '', channelID: CHANNEL, name: 'Dave’s' },
  objectID: 'obj1',
  pinnedAt: POSTED,
}

const endorsed = () =>
  [...docStore.keys()].filter((k) => k.startsWith('endorse/pin:'))

/** Long enough for a pass that was going to write to have written. */
const quiet = () => new Promise((r) => setTimeout(r, 200))

describe('integration: a block and the pin endorsements', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useFeedStore.setState({
      manifests: {
        [CHANNEL]: {
          version: 1,
          name: 'Dave’s',
          description: '',
          authorPubkey: 'ed25519:aa',
          authorDidDht: DAVE,
          publishedAt: POSTED,
          visibility: 'public',
          items: [],
        } as ChannelManifest,
      },
    })
    usePinStore.setState({ pinned: [PIN] })
  })
  afterEach(cleanup)

  it('endorses nothing until the block list is read', async () => {
    renderHook(() => usePinDocsMirror())
    await quiet()
    expect(endorsed(), 'not before anybody knows who is blocked').toEqual([])

    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    await waitFor(() => expect(endorsed()).toHaveLength(1))
  })

  it('leaves a blocked author’s pins unendorsed, and endorses them again on unblock', async () => {
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    renderHook(() => usePinDocsMirror())
    await waitFor(() => expect(endorsed()).toHaveLength(1))

    // The block withdraws the record; what is under test is that nothing writes it back.
    useModerationStore.setState({
      moderation: {
        blocked: { [DAVE]: null },
        mutedPeople: [],
        mutedChannels: [],
      },
    })
    for (const key of endorsed()) docStore.delete(key)
    usePinStore.setState({ pinned: [{ ...PIN }] })
    await quiet()
    expect(endorsed(), 'the pin is kept and not counted').toEqual([])
    expect(usePinStore.getState().pinned).toHaveLength(1)

    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    await waitFor(() => expect(endorsed()).toHaveLength(1))
  })
})
