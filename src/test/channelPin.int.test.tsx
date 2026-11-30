// Pinning a whole channel of somebody else's, as the screen sees it.
//
// A press is one command, `pin-channel` or `unpin-channel`; the Curator reads the channel and
// sends a `pin` of each post not kept as it reads, or an `unpin` of each kept — tested in
// `pin_curator::pending`. What this tier owns is the command a press sends and the channel's
// pin showing it at once.

import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/visit', async () =>
  (await import('./fakeModules')).fakeVisitModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { ChannelView } from '../components/channel/ChannelView'
import { PinSidebar } from '../components/pin/PinSidebar'
import type { ItemRef, SubscriptionRef } from '../core/types'
import { useFeedStore } from '../stores/feed'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  holdPin,
  mountAs,
  pendingWork,
  pinsFromCurator,
  publishTextPost,
  resetAllStores,
} from './setupFakeApp'

// Pin identity is (channelID, publishedAt). Two posts published within the same millisecond
// collide on that key — the documented "vanishingly unlikely" production edge, but trivial
// to hit when the in-memory fake publishes back-to-back.
async function tickMs(): Promise<void> {
  await new Promise((r) => setTimeout(r, 3))
}

async function setup(): Promise<{
  alice: FakeAccount
  bob: FakeAccount
  channel: { channelID: string; channelKey: string }
  sub: SubscriptionRef
  posts: ItemRef[]
}> {
  const app = createFakeApp()
  const alice = app.createAccount({
    did: 'did:plc:alice',
    handle: 'alice.test',
  })
  const bob = app.createAccount({ did: 'did:plc:bob', handle: 'bob.test' })
  const created = await authorCreateChannel(alice, { name: "Alice's voice" })
  const channel = {
    channelID: created.channelID,
    channelKey: created.channelKey,
  }
  const one = await publishTextPost(alice, channel, 'post one')
  await tickMs()
  const two = await publishTextPost(alice, channel, 'post two')
  const sub: SubscriptionRef = {
    authorHandle: alice.handle,
    authorDID: alice.did,
    didDht: alice.didDht,
    channelID: channel.channelID,
    channelKey: channel.channelKey,
    addedAt: new Date().toISOString(),
  }
  mountAs(bob, { subscriptions: [sub] })
  await pinsFromCurator(bob)
  render(
    <ChannelView
      authorHandle={alice.handle}
      channelID={channel.channelID}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
  await screen.findByText('post one')
  return { alice, bob, channel, sub, posts: [one, two] }
}

describe('integration: channel pin', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  it('asks the Curator to pin the channel, and shows it kept at once', async () => {
    const { channel } = await setup()
    const pinBtn = await screen.findByTitle(/Pin this channel to your storage/)
    expect(pinBtn).toHaveAttribute('aria-pressed', 'false')

    await userEvent.click(pinBtn)

    expect(pendingWork()).toEqual([
      { verb: 'pin-channel', channelID: channel.channelID },
    ])
    await waitFor(() =>
      expect(screen.getByTitle(/Unpin this channel/)).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
  })

  it('catches up with the same command once a post is not kept as it reads', async () => {
    const { alice, bob, channel, sub, posts } = await setup()
    for (const item of posts)
      await holdPin(bob, {
        item,
        channel: {
          authorHandle: alice.didDht,
          channelID: channel.channelID,
          name: "Alice's voice",
        },
        objectID: item.id,
        attachmentObjectIDs: [],
        pinnedAt: new Date().toISOString(),
      })
    await screen.findByTitle(/Unpin this channel/)

    await tickMs()
    await publishTextPost(alice, channel, 'post three')
    await act(async () => {
      await useFeedStore.getState().refreshChannel(sub)
    })
    await userEvent.click(await screen.findByTitle(/Catch up — pin new items/))

    expect(pendingWork()).toEqual([
      { verb: 'pin-channel', channelID: channel.channelID },
    ])
    await screen.findByTitle(/Unpin this channel/)
  })

  it('unpins the channel through the confirm, and shows it let go at once', async () => {
    const { alice, bob, channel, posts } = await setup()
    for (const item of posts)
      await holdPin(bob, {
        item,
        channel: {
          authorHandle: alice.didDht,
          channelID: channel.channelID,
          name: "Alice's voice",
        },
        objectID: item.id,
        attachmentObjectIDs: [],
        pinnedAt: new Date().toISOString(),
      })

    await userEvent.click(await screen.findByTitle(/Unpin this channel/))
    expect(pendingWork()).toEqual([])
    await userEvent.click(
      await screen.findByRole('button', { name: 'Unpin all' }),
    )

    expect(pendingWork()).toEqual([
      { verb: 'unpin-channel', channelID: channel.channelID },
    ])
    await waitFor(() =>
      expect(
        screen.getByTitle(/Pin this channel to your storage/),
      ).toBeInTheDocument(),
    )
  })

  it('shows the pins a channel pin sends as one row in the sidebar', async () => {
    const { channel, posts } = await setup()
    render(<PinSidebar />)
    const at = new Date().toISOString()
    usePendingStore.getState().apply([
      ...posts.map((p, i) => ({
        verb: 'pin' as const,
        target: { channelID: channel.channelID, publishedAt: p.publishedAt },
        pinnedAt: at,
        id: `p${i}`,
        at,
      })),
      {
        verb: 'pin' as const,
        target: {
          channelID: channel.channelID,
          publishedAt: posts[0].publishedAt,
          file: 'bafkfile',
        },
        pinnedAt: at,
        id: 'file',
        at,
      },
    ])

    const queue = await screen.findByRole('list', { name: 'Upload queue' })
    expect(within(queue).getByText('Pinning 2 posts')).toBeInTheDocument()
    expect(within(queue).getAllByText(/^Pinning/)).toHaveLength(2)
  })
})
