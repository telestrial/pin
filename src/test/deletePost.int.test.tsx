// Deleting your own post, as the screen sees it.
//
// The delete is a Curator command: accepted at once, finished by the pending loop in the
// background (`pin_curator::pending`, tested there — the commit, the withdrawals, the
// reposts, the bytes). What this tier owns is the other half: the post is gone from your
// screens from the moment the command is accepted, and stays gone while the Curator works,
// whichever device of yours accepted it.

import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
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

import { Home, type View } from '../components/Home'
import { HomeFeed } from '../components/HomeFeed'
import { PinSidebar } from '../components/pin/PinSidebar'
import type { FeedEntry } from '../core/feed'
import type { ItemRef } from '../core/types'
import { command } from '../lib/api'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  mountAs,
  publishTextPost,
  recordOwnChannel,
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
  await recordOwnChannel(me, {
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

  it("leaves the post's own page for where you came from", async () => {
    const entry: FeedEntry = {
      item: post,
      channel: {
        authorHandle: '',
        authorDidDht: me.didDht,
        channelID: channel.channelID,
        name: 'Mine',
      },
    }
    const came: View = {
      kind: 'viewing-channel',
      authorHandle: '',
      channelID: channel.channelID,
    }
    let current: View = { kind: 'reading', entry, returnTo: came }
    function Page() {
      const [view, setView] = useState<View>(current)
      current = view
      return <Home view={view} setView={setView} />
    }
    render(<Page />)
    await waitFor(() =>
      expect(screen.getAllByText(BODY).length).toBeGreaterThan(0),
    )

    vi.spyOn(window, 'prompt').mockReturnValue('DELETE')
    await userEvent.click(
      screen.getByTitle('Retract from your channel and storage'),
    )

    await waitFor(() => expect(current).toBe(came))
  })

  it("the ⋯ on a post's own page edits it, and deletes it back to where you came from", async () => {
    const entry: FeedEntry = {
      item: post,
      channel: {
        authorHandle: '',
        authorDidDht: me.didDht,
        channelID: channel.channelID,
        name: 'Mine',
      },
    }
    const came: View = {
      kind: 'viewing-channel',
      authorHandle: '',
      channelID: channel.channelID,
    }
    const reading: View = { kind: 'reading', entry, returnTo: came }
    let current: View = reading
    function Page() {
      const [view, setView] = useState<View>(current)
      current = view
      return <Home view={view} setView={setView} />
    }
    render(<Page />)
    // The ⋯ in the bar with Back, found afresh each time: leaving for the editor and
    // coming back draws a new page.
    const more = async () =>
      within(
        (await screen.findByText('Back to Mine')).parentElement as HTMLElement,
      ).getByRole('button', { name: 'More' })

    await userEvent.click(await more())
    await userEvent.click(screen.getByRole('menuitem', { name: 'Edit post' }))
    expect(current).toMatchObject({ kind: 'editing-post', returnTo: reading })
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
    expect(current).toBe(reading)

    vi.spyOn(window, 'prompt').mockReturnValue('DELETE')
    await userEvent.click(await more())
    await userEvent.click(screen.getByRole('menuitem', { name: 'Delete post' }))
    await waitFor(() => expect(current).toBe(came))
  })

  it("the post's ⋯ on a channel page edits it and comes back", async () => {
    const came: View = {
      kind: 'viewing-channel',
      authorHandle: '',
      channelID: channel.channelID,
    }
    let current: View = came
    function Page() {
      const [view, setView] = useState<View>(current)
      current = view
      return <Home view={view} setView={setView} />
    }
    render(<Page />)
    await waitFor(() => expect(screen.getByText(BODY)).toBeInTheDocument())

    const row = screen.getByText(BODY).closest('li') as HTMLElement
    await userEvent.click(within(row).getByRole('button', { name: 'More' }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Edit post' }))

    expect(current).toMatchObject({
      kind: 'editing-post',
      channelID: channel.channelID,
      item: { publishedAt: post.publishedAt },
      returnTo: came,
    })
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
    expect(current).toBe(came)
  })

  it('deleting the channel takes it out of your channels on the press and leaves the rest in flight', async () => {
    let current: View = {
      kind: 'viewing-channel',
      authorHandle: '',
      channelID: channel.channelID,
    }
    function Page() {
      const [view, setView] = useState<View>(current)
      current = view
      return <Home view={view} setView={setView} />
    }
    render(<Page />)
    vi.spyOn(window, 'prompt').mockReturnValue('DELETE')
    await userEvent.click(await screen.findByTitle('Delete this channel'))

    await waitFor(() => expect(current).toEqual({ kind: 'idle' }))
    // Out of the settings the Curator answers with, at once.
    await waitFor(() =>
      expect(
        useAuthStore
          .getState()
          .myChannels.some((c) => c.channelID === channel.channelID),
      ).toBe(false),
    )
    // The rest is the pending loop's, and the record names no key in the clear.
    expect(pendingKeys()).toHaveLength(1)
    const record = new TextDecoder().decode(docStore.get(pendingKeys()[0]))
    expect(JSON.parse(record).work).toMatchObject({
      verb: 'delete-channel',
      channelID: channel.channelID,
    })
    expect(record).not.toContain(channel.channelKey)
    expect(usePendingStore.getState().commands).toMatchObject([
      { verb: 'delete-channel', channelID: channel.channelID },
    ])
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
