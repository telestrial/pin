// Taking a file out of your own post, as the screen sees it.
//
// The removal is a Curator command, `remove-file`: accepted at once, finished by the pending
// loop (`pin_curator::pending`, tested there — the commit, the withdrawals, the bytes). What
// this tier owns is the other half: the file is gone from the post on your screens from the
// press, the post and its words stay, and the sidebar says the work is in flight.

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
import { appendItemToChannel, buildItemRef } from '../core/channels'
import type { ItemRef } from '../core/types'
import { command } from '../lib/api'
import { commitChannelManifest } from '../lib/channelLocator'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  loadChannelManifest,
  mountAs,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

const BODY = 'a post with two files'

let me: FakeAccount
let channel: { channelID: string; channelKey: string }
let post: ItemRef
const stops: (() => void)[] = []

function pendingKeys(): string[] {
  return [...docStore.keys()].filter((k) => k.startsWith('pending/'))
}

async function owningAPostWithFiles() {
  const app = createFakeApp()
  me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
  const created = await authorCreateChannel(me, { name: 'Mine' })
  channel = { channelID: created.channelID, channelKey: created.channelKey }

  const file = async (size: number) => {
    const up = await me.client.uploadItem(new Uint8Array(size).fill(7))
    return {
      url: up.itemURL,
      mimeType: 'application/octet-stream',
      filename: `file-${size}.bin`,
      byteSize: size,
      contentHash: up.contentHash,
      objectID: up.id,
    }
  }
  const attachments = [await file(1000), await file(2000)]
  const bytes = new TextEncoder().encode(BODY)
  const built = await buildItemRef(await me.client.uploadItem(bytes), {
    type: 'text',
    title: '',
    summary: BODY,
    mimeType: 'text/markdown',
    bytes,
  })
  post = { ...built, attachments }
  const current = await loadChannelManifest(me, channel)
  await commitChannelManifest(
    me.appKeyHex,
    channel.channelKey,
    await appendItemToChannel(current, post),
  )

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

function removeButtons() {
  return screen.queryAllByTitle(/^Remove this file from the post/)
}

describe('integration: removing a file from your own post', () => {
  beforeEach(async () => {
    resetAllStores()
    usePendingStore.setState({ commands: [] })
    await owningAPostWithFiles()
  })

  afterEach(() => {
    for (const stop of stops.splice(0)) stop()
    for (const key of pendingKeys()) docStore.delete(key)
    cleanup()
    vi.restoreAllMocks()
  })

  it('takes the file out of the post on the press, while the Curator finishes it', async () => {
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
    await waitFor(() => expect(removeButtons()).toHaveLength(2))

    vi.spyOn(window, 'confirm').mockReturnValue(true)
    await userEvent.click(
      screen.getByTitle('Remove this file from the post (1 KB)'),
    )

    await waitFor(() => expect(removeButtons()).toHaveLength(1))
    expect(
      screen.getByTitle('Remove this file from the post (2 KB)'),
    ).toBeInTheDocument()
    expect(screen.getByText(BODY)).toBeInTheDocument()
    // Accepted, not done: the record of it is what the Curator finishes from.
    expect(pendingKeys()).toHaveLength(1)
    const record = new TextDecoder().decode(docStore.get(pendingKeys()[0]))
    expect(JSON.parse(record).work).toEqual({
      verb: 'remove-file',
      channelID: channel.channelID,
      publishedAt: post.publishedAt,
      url: post.attachments?.[0].url,
    })
    expect(screen.getByText('Removing a file')).toBeInTheDocument()
  })
})
