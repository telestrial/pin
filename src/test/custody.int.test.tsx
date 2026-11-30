// Pinning somebody else's post, as the screen sees it.
//
// A press is a command to the Curator (`pin` / `unpin`), whose pending loop reads the post,
// mirrors its bytes into this identity's scope and records the pin — all tested in
// `pin_curator::pending`. What this tier owns is the screen's half: the command a press
// sends, the press showing at once, and what the pins the Curator holds look like on the
// post they keep — including after its author edits or retracts it.
//
// "Custody" is the architectural promise of Pin: an author's edit or retraction doesn't
// reach into your library. This tier sees it as a held record outliving the feed's copy.

import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { HomeFeed } from '../components/HomeFeed'
import type { ItemRef, SubscriptionRef } from '../core/types'
import { useFeedStore } from '../stores/feed'
import { usePinStore } from '../stores/pin'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  editTextPost,
  type FakeAccount,
  holdPin,
  mountAs,
  pendingWork,
  pinsFromCurator,
  publishTextPost,
  resetAllStores,
  retractTextPost,
} from './setupFakeApp'

// Alice publishes one post to a fresh channel; bob reads it, with his pins kept current
// from the Curator as the running app keeps them.
async function setup(): Promise<{
  alice: FakeAccount
  bob: FakeAccount
  channel: { channelID: string; channelKey: string; name: string }
  sub: SubscriptionRef
  item: ItemRef
}> {
  const app = createFakeApp()
  const alice = app.createAccount({
    did: 'did:plc:alice',
    handle: 'alice.test',
  })
  const bob = app.createAccount({ did: 'did:plc:bob', handle: 'bob.test' })
  const channel = await authorCreateChannel(alice, { name: "Alice's voice" })
  const item = await publishTextPost(
    alice,
    { channelID: channel.channelID, channelKey: channel.channelKey },
    'hello from alice',
  )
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
    <HomeFeed
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
    />,
  )
  await screen.findByText('hello from alice')
  return {
    alice,
    bob,
    channel: { ...channel, name: "Alice's voice" },
    sub,
    item,
  }
}

/** Bob's kept copy of `item`, as the Curator's pin of it leaves the record. */
async function holdCopy(
  bob: FakeAccount,
  alice: FakeAccount,
  channel: { channelID: string; name: string },
  item: ItemRef,
) {
  await holdPin(bob, {
    item,
    channel: {
      authorHandle: alice.didDht,
      channelID: channel.channelID,
      name: channel.name,
    },
    objectID: item.id,
    attachmentObjectIDs: [],
    pinnedAt: new Date().toISOString(),
  })
}

/** The pending records, whole, by command id. */
function pendingRecords(): Record<string, { cancelled?: boolean }> {
  return Object.fromEntries(
    [...docStore.entries()]
      .filter(([k]) => k.startsWith('pending/'))
      .map(([k, v]) => [
        k.slice('pending/'.length, -1),
        JSON.parse(new TextDecoder().decode(v as Uint8Array)),
      ]),
  )
}

describe('integration: custody', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  it('a press asks the Curator to keep the post and shows it kept at once', async () => {
    const { channel, item } = await setup()
    const pinButton = screen.getByTitle(/Pin to your storage/)
    expect(pinButton).toHaveAttribute('aria-pressed', 'false')

    await userEvent.click(pinButton)

    expect(pendingWork()).toEqual([
      {
        verb: 'pin',
        target: { channelID: channel.channelID, publishedAt: item.publishedAt },
        pinnedAt: expect.any(String),
      },
    ])
    expect(screen.getByTitle(/Unpin from your storage/)).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('a pin the Curator holds shows as kept, and as behind once its author edits', async () => {
    const { alice, bob, channel, sub, item } = await setup()
    await holdCopy(bob, alice, channel, item)
    await waitFor(() =>
      expect(screen.getByTitle(/Unpin from your storage/)).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )

    await editTextPost(alice, channel, item.id, 'hello from alice (updated)')
    await act(async () => {
      await useFeedStore.getState().refreshChannel(sub)
    })
    await screen.findByText('hello from alice (updated)')
    expect(
      screen.getByTitle(/Update your pinned copy to the current version/),
    ).toBeInTheDocument()
    // The author's edit doesn't reach into bob's library.
    expect(usePinStore.getState().pinned[0].item.summary).toBe(
      'hello from alice',
    )
  })

  it('pressing a post that has moved on asks for a pin of it again', async () => {
    const { alice, bob, channel, sub, item } = await setup()
    await holdCopy(bob, alice, channel, item)
    await editTextPost(alice, channel, item.id, 'v2 body')
    await act(async () => {
      await useFeedStore.getState().refreshChannel(sub)
    })

    await userEvent.click(
      await screen.findByTitle(
        /Update your pinned copy to the current version/,
      ),
    )

    expect(pendingWork()).toEqual([
      expect.objectContaining({
        verb: 'pin',
        target: { channelID: channel.channelID, publishedAt: item.publishedAt },
      }),
    ])
    expect(screen.getByTitle(/Unpin from your storage/)).toBeInTheDocument()
  })

  it('a second press lets it go at once, cancelling the pin still pending', async () => {
    const { channel, item } = await setup()
    await userEvent.click(screen.getByTitle(/Pin to your storage/))
    const [pinID] = Object.keys(pendingRecords())

    await userEvent.click(screen.getByTitle(/Unpin from your storage/))

    expect(pendingRecords()[pinID]?.cancelled).toBe(true)
    expect(pendingWork()).toContainEqual({
      verb: 'unpin',
      target: { channelID: channel.channelID, publishedAt: item.publishedAt },
    })
    expect(screen.getByTitle(/Pin to your storage/)).toHaveAttribute(
      'aria-pressed',
      'false',
    )
  })

  it("Alice retracts; the post leaves Bob's feed and his kept copy stays", async () => {
    const { alice, bob, channel, sub, item } = await setup()
    await holdCopy(bob, alice, channel, item)
    await waitFor(() => expect(usePinStore.getState().pinned).toHaveLength(1))

    await retractTextPost(alice, channel, item.id)
    await act(async () => {
      await useFeedStore.getState().refreshChannel(sub)
    })

    await waitFor(() =>
      expect(screen.queryByText('hello from alice')).not.toBeInTheDocument(),
    )
    const pinned = usePinStore.getState().pinned
    expect(pinned).toHaveLength(1)
    expect(pinned[0].item.summary).toBe('hello from alice')
  })
})
