// Deleting your own post, as the screen sees it.
//
// The delete is a Curator command: accepted at once, finished by the pending loop in the
// background (`pin_curator::pending`, tested there — the commit, the withdrawals, the
// reposts, the bytes). What this tier owns is the other half: the post is gone from your
// screens from the moment the command is accepted, and stays gone while the Curator works,
// whichever device of yours accepted it.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)
vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)

import { HomeFeed } from '../components/HomeFeed'
import { PinSidebar } from '../components/pin/PinSidebar'
import type { ItemRef } from '../core/types'
import { command } from '../lib/api'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  mountAs,
  publishTextPost,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

const BODY = 'a post I will regret'

let me: FakeAccount
let channel: { channelID: string; channelKey: string }
let post: ItemRef
const stops: (() => void)[] = []

function pendingKeys(): string[] {
  return [...docStore.keys()].filter((k) => k.startsWith('pending/'))
}

async function owningAPost() {
  const app = createFakeApp()
  me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
  const created = await authorCreateChannel(me, { name: 'Mine' })
  channel = { channelID: created.channelID, channelKey: created.channelKey }
  post = await publishTextPost(me, channel, BODY)
  mountAs(me)
  stops.push(await settingsFromCurator(me))
  await command({
    verb: 'record-own-channel',
    channelKey: channel.channelKey,
    name: 'Mine',
    visibility: 'public',
    showOnProfile: true,
  })
  stops.push(keepPendingCurrent(me.appKeyHex))
}

function renderFeed() {
  render(
    <>
      <HomeFeed
        onItemClick={() => {}}
        onChannelClick={() => {}}
        onHandleClick={() => {}}
      />
      <PinSidebar />
    </>,
  )
}

describe('integration: deleting your own post', () => {
  beforeEach(async () => {
    resetAllStores()
    usePendingStore.setState({ commands: [] })
    await owningAPost()
  })

  afterEach(() => {
    for (const stop of stops.splice(0)) stop()
    // The fake doc outlives a test; what these made is theirs to take away.
    for (const key of pendingKeys()) docStore.delete(key)
    cleanup()
    vi.restoreAllMocks()
  })

  it('is gone from the feed on the press, while the Curator finishes it', async () => {
    renderFeed()
    await waitFor(() => expect(screen.getByText(BODY)).toBeInTheDocument())

    vi.spyOn(window, 'prompt').mockReturnValue('DELETE')
    await userEvent.click(
      screen.getByTitle('Retract from your channel and storage'),
    )

    await waitFor(() => expect(screen.queryByText(BODY)).toBeNull())
    // Accepted, not done: the record of it is what the Curator finishes from.
    expect(pendingKeys()).toHaveLength(1)
    expect(screen.getByText('Deleting a post')).toBeInTheDocument()
  })

  it('stays gone on a device that only read the pending record', async () => {
    renderFeed()
    await waitFor(() => expect(screen.getByText(BODY)).toBeInTheDocument())

    // Accepted elsewhere: nothing here pressed anything, the record arrives in the doc.
    await command({
      verb: 'delete-post',
      channelID: channel.channelID,
      publishedAt: post.publishedAt,
    })

    await waitFor(() => expect(screen.queryByText(BODY)).toBeNull())
    expect(usePendingStore.getState().commands).toMatchObject([
      {
        verb: 'delete-post',
        channelID: channel.channelID,
        publishedAt: post.publishedAt,
      },
    ])
  })
})
