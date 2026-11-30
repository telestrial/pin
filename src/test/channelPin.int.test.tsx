// Pinning a whole channel of somebody else's, as the screen sees it.
//
// Until a channel's pin is a command of its own, the channel's pin button sends one `pin`
// per post not already kept as it reads, and one `unpin` per post kept. What this tier owns
// is which commands a press sends and the channel's pin showing them at once; the Curator's
// side of each is tested in `pin_curator::pending`.

import { act, render, screen, waitFor } from '@testing-library/react'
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
import type { ItemRef, SubscriptionRef } from '../core/types'
import { useFeedStore } from '../stores/feed'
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

/** The posts each pending command of `verb` names, in sorted order. */
function named(verb: 'pin' | 'unpin'): string[] {
  return pendingWork()
    .filter((w) => w.verb === verb)
    .map((w) => (w.target as { publishedAt: string }).publishedAt)
    .sort()
}

describe('integration: channel pin', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  it('pins every post, and shows the channel kept at once', async () => {
    const { posts } = await setup()
    const pinBtn = await screen.findByTitle(/Pin this channel to your storage/)
    expect(pinBtn).toHaveAttribute('aria-pressed', 'false')

    await userEvent.click(pinBtn)

    expect(named('pin')).toEqual(posts.map((p) => p.publishedAt).sort())
    await waitFor(() =>
      expect(screen.getByTitle(/Unpin this channel/)).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
  })

  it('catches up by pinning only the post not kept as it reads', async () => {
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
    const three = await publishTextPost(alice, channel, 'post three')
    await act(async () => {
      await useFeedStore.getState().refreshChannel(sub)
    })
    await userEvent.click(await screen.findByTitle(/Catch up — pin new items/))

    expect(named('pin')).toEqual([three.publishedAt])
  })

  it('unpins every post kept, through the confirm', async () => {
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

    expect(named('unpin')).toEqual(posts.map((p) => p.publishedAt).sort())
    await waitFor(() =>
      expect(
        screen.getByTitle(/Pin this channel to your storage/),
      ).toBeInTheDocument(),
    )
  })
})
