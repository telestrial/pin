// Deleting your own channel, as the feed sees it.
//
// The delete removes the channel from the feed, then from the owned set and the watches,
// then reclaims its bytes. Two hooks react to the owned set and the watches moving: the
// channel reader, which rebuilds the whole feed from `readChannels()`, and the read set,
// which recomputes `readChannels()` itself — asynchronously. A rebuild started from the
// read set as it stood before the recompute still names the deleted channel, reads it
// through a locator that still points at its manifest, and writes whatever that read
// gave back over the feed after the channel was taken out of it.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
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

import { HomeFeed } from '../components/HomeFeed'
import { retractChannel } from '../lib/channelWrites'
import { useChannelReader } from '../lib/hooks/useChannelReader'
import { useReading } from '../lib/hooks/useReading'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  mountAs,
  publishTextPost,
  resetAllStores,
} from './setupFakeApp'

afterEach(cleanup)

beforeEach(() => {
  resetAllStores()
  docStore.clear()
})

function Home() {
  useChannelReader()
  useReading()
  return (
    <HomeFeed
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
    />
  )
}

describe('deleting your own channel', () => {
  it('leaves nothing of it in the feed, neither its posts nor an error', async () => {
    const app = createFakeApp()
    const alice = app.createAccount({
      did: 'did:plc:alice',
      handle: 'alice.test',
    })
    const kept = await authorCreateChannel(alice, { name: 'Kept' })
    const doomed = await authorCreateChannel(alice, { name: 'Doomed' })
    await publishTextPost(
      alice,
      { channelID: kept.channelID, channelKey: kept.channelKey },
      'a post that stays',
    )
    await publishTextPost(
      alice,
      { channelID: doomed.channelID, channelKey: doomed.channelKey },
      'a post that goes',
    )

    const own = (c: typeof kept, name: string) => ({
      channelID: c.channelID,
      channelKey: c.channelKey,
      name,
    })
    mountAs(alice, {
      myChannels: [own(kept, 'Kept'), own(doomed, 'Doomed')],
      subscriptions: [kept, doomed].map((c) => ({
        authorHandle: '',
        authorDID: '',
        didDht: alice.didDht,
        channelID: c.channelID,
        channelKey: c.channelKey,
        addedAt: '2026-11-03T00:00:00.000Z',
      })),
    })
    render(<Home />)
    await waitFor(() =>
      expect(screen.getByText('a post that goes')).toBeInTheDocument(),
    )
    expect(screen.getByText('a post that stays')).toBeInTheDocument()

    // What the delete button does (`Home`'s `handleUnpinChannel`), in its order.
    const { objectIDs } = await retractChannel(own(doomed, 'Doomed'))
    useAuthStore.getState().forgetOwnChannel(doomed.channelID)
    for (const id of objectIDs) await alice.client.deleteObject(id)

    // Every refresh the delete started has landed: the feed is idle and has been
    // rebuilt since, and the kept channel is back in it.
    const before = useFeedStore.getState().lastRefreshedAt
    await waitFor(() => {
      const s = useFeedStore.getState()
      expect(s.loading).toBe(false)
      expect(s.lastRefreshedAt).not.toBe(before)
    })
    await waitFor(() =>
      expect(screen.getByText('a post that stays')).toBeInTheDocument(),
    )

    expect(useFeedStore.getState().errors).toEqual([])
    expect(screen.queryByText(/failed to\s+load/)).toBeNull()
    expect(screen.queryByText('a post that goes')).toBeNull()
  })
})
