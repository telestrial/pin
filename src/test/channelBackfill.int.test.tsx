// How often a channel page reads a channel it holds no manifest for.
//
// The read set is rebuilt on doc changes, so the page's subscription is a new object each
// time. Keying the backfill on that object read a channel that never answered once per
// rebuild — every few seconds for a private channel a request was waiting on. A watched
// channel is read by the page's own browse, which knows what a locked one is, so the
// backfill leaves it alone; one read only through a followed person is backfilled once.

import { act, cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)

import { ChannelView } from '../components/channel/ChannelView'
import type { SubscriptionRef } from '../core/types'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useReadingStore } from '../stores/reading'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const AUTHOR = 'did:dht:quiet'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'quietchannel0001'

const SUB: SubscriptionRef = {
  authorHandle: '',
  authorDID: '',
  didDht: AUTHOR,
  channelID: CHANNEL,
  channelKey: KEY,
  cachedName: 'Quiet',
  addedAt: '2026-10-01T00:00:00.000Z',
}

function view() {
  return render(
    <ChannelView
      authorHandle=""
      channelID={CHANNEL}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
}

/** A reader that never answers, counting what it was asked. */
function unanswering() {
  const reader = vi.fn(async () => {
    throw new Error('nothing to read')
  })
  useFeedStore.setState({ channelReader: reader })
  return reader
}

/** What a doc change does to the read set: the same channels, as new objects. */
async function rebuildReadSet(times: number) {
  for (let i = 0; i < times; i++) {
    await act(async () => {
      useReadingStore.getState().setChannels([{ ...SUB }])
    })
  }
}

describe('integration: a channel page with no manifest held', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })
  afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
  })

  it('leaves a watched channel to the page’s own read', async () => {
    useAuthStore.setState({ subscriptions: [SUB] })
    const reader = unanswering()
    view()
    await rebuildReadSet(3)

    expect(reader).not.toHaveBeenCalled()
  })

  it('backfills a channel read through a followed person once', async () => {
    const reader = unanswering()
    useReadingStore.getState().setChannels([{ ...SUB }])
    view()
    await rebuildReadSet(3)

    expect(reader).toHaveBeenCalledTimes(1)
  })
})
