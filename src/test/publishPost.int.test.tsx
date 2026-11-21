// Publishing a post, as the screen sees it.
//
// A post is a Curator command made once its bytes are up: its picked files are staged on
// this device and uploaded while the composer waits, then `publish-post` names the upload
// and is accepted at once with the post's moment, and the pending loop uploads the words and
// commits in the background (`pin_curator::pending` and `uploads`, tested there). What this
// tier owns is the screen's half: the composer waits on the files and says how far along
// they are, leaving gives them back, the post is a row from the press, marked as publishing,
// and becomes the real post when its channel's record holds it — whichever instance
// committed it.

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
vi.mock('../lib/people', () => ({ mentionCandidates: async () => [] }))

import { Compose } from '../components/Compose'
import { HomeFeed } from '../components/HomeFeed'
import { PinSidebar } from '../components/pin/PinSidebar'
import { appendItemToChannel, buildItemRef } from '../core/channels'
import { commitChannelManifest } from '../lib/channelLocator'
import { followOwnManifests } from '../lib/hooks/useOwnManifests'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { usePendingStore } from '../stores/pending'
import { useToastStore } from '../stores/toast'
import {
  fakeDocStore as docStore,
  fakeAbandoned,
  fakeStaged,
  fakeUploads,
  holdFakeUploads,
} from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  loadChannelManifest,
  mountAs,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

const BODY = 'first light over the harbour'

let me: FakeAccount
let channel: { channelID: string; channelKey: string }
const stops: (() => void)[] = []

function pendingRecords(): { key: string; value: Record<string, unknown> }[] {
  return [...docStore.entries()]
    .filter(([k]) => k.startsWith('pending/'))
    .map(([key, v]) => ({
      key,
      value: JSON.parse(new TextDecoder().decode(v as Uint8Array)),
    }))
}

async function owningAChannel() {
  const app = createFakeApp()
  me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
  const created = await authorCreateChannel(me, { name: 'Mine' })
  channel = { channelID: created.channelID, channelKey: created.channelKey }
  mountAs(me)
  stops.push(await settingsFromCurator(me))
  const { command } = await import('../lib/api')
  await command({
    verb: 'record-own-channel',
    channelKey: channel.channelKey,
    name: 'Mine',
    visibility: 'public',
    showOnProfile: true,
  })
  stops.push(keepPendingCurrent(me.appKeyHex))
  stops.push(followOwnManifests(me.appKeyHex))
}

/** What the Curator's pending loop ends with: the channel's record holding the post at the
 *  moment the command was accepted. */
async function curatorCommits(publishedAt: string) {
  const bytes = new TextEncoder().encode(BODY)
  const item = {
    ...(await buildItemRef(await me.client.uploadItem(bytes), {
      type: 'text',
      title: '',
      summary: BODY,
      mimeType: 'text/markdown',
      bytes,
    })),
    publishedAt,
  }
  const manifest = await appendItemToChannel(
    await loadChannelManifest(me, channel),
    item,
  )
  await commitChannelManifest(me.appKeyHex, channel.channelKey, manifest)
}

describe('integration: publishing a post', () => {
  beforeEach(async () => {
    resetAllStores()
    usePendingStore.setState({ commands: [] })
    fakeStaged.clear()
    fakeUploads.clear()
    fakeAbandoned.length = 0
    holdFakeUploads(null)
    await owningAChannel()
  })

  afterEach(() => {
    for (const stop of stops.splice(0)) stop()
    for (const key of [...docStore.keys()].filter((k) =>
      k.startsWith('pending/'),
    ))
      docStore.delete(key)
    cleanup()
    vi.restoreAllMocks()
  })

  it('is a publishing row from the press, then the post once its channel holds it', async () => {
    const myChannels = useAuthStore.getState().myChannels
    render(
      <>
        <Compose channels={myChannels} />
        <HomeFeed
          onItemClick={() => {}}
          onChannelClick={() => {}}
          onHandleClick={() => {}}
        />
      </>,
    )
    const user = userEvent.setup()
    const box = await screen.findByPlaceholderText(
      'What are you thinking about?',
    )
    await user.click(box)
    await user.type(box, BODY)
    await user.upload(
      document.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['png bytes'], 'harbour.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Publish' }))

    // Accepted once the file was up: the record names what the upload made, and no device,
    // since nothing is left that only this one holds.
    await waitFor(() => expect(pendingRecords()).toHaveLength(1))
    const { work } = pendingRecords()[0].value as {
      work: {
        verb: string
        body: string
        device?: string
        publishedAt: string
        files: { from: string; objectID: string; filename: string }[]
      }
    }
    expect(work.verb).toBe('publish-post')
    expect(work.body).toBe(BODY)
    expect(work.device).toBeUndefined()
    expect(work.files).toHaveLength(1)
    expect(work.files[0]).toMatchObject({
      from: 'uploaded',
      filename: 'harbour.png',
    })
    expect(fakeStaged.size).toBe(0)
    expect(fakeUploads.size).toBe(0)

    // On screen at once, as publishing, with its file.
    expect(await screen.findByText(BODY)).toBeInTheDocument()
    expect(screen.getByText('Publishing…')).toBeInTheDocument()
    expect(await screen.findByAltText('harbour.png')).toBeInTheDocument()

    // The Curator commits; the row is the post now, though the record is still there.
    await curatorCommits(work.publishedAt)
    await waitFor(() => expect(screen.queryByText(/^Publishing/)).toBeNull())
    expect(screen.getAllByText(BODY)).toHaveLength(1)
    expect(pendingRecords()).toHaveLength(1)
  })

  it('a publish cancelled from the sidebar leaves the feed and is marked for the Curator', async () => {
    const myChannels = useAuthStore.getState().myChannels
    render(
      <>
        <Compose channels={myChannels} />
        <HomeFeed
          onItemClick={() => {}}
          onChannelClick={() => {}}
          onHandleClick={() => {}}
        />
        <PinSidebar />
      </>,
    )
    const user = userEvent.setup()
    const box = await screen.findByPlaceholderText(
      'What are you thinking about?',
    )
    await user.click(box)
    await user.type(box, BODY)
    await user.click(screen.getByRole('button', { name: 'Publish' }))
    expect(await screen.findByText(BODY)).toBeInTheDocument()

    await user.click(
      await screen.findByRole('button', { name: 'Cancel publishing a post' }),
    )
    await waitFor(() => expect(screen.queryByText(BODY)).toBeNull())
    expect(screen.getByText('Cancelling…')).toBeInTheDocument()
    expect(pendingRecords()[0].value.cancelled).toBe(true)
  })

  it('waits on its files, saying how far along, and makes no post until they are up', async () => {
    let release = () => {}
    holdFakeUploads(() => new Promise<void>((r) => (release = r)))
    render(<Compose channels={useAuthStore.getState().myChannels} />)
    const user = userEvent.setup()
    const box = await screen.findByPlaceholderText(
      'What are you thinking about?',
    )
    await user.click(box)
    await user.type(box, BODY)
    await user.upload(
      document.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['png bytes'], 'harbour.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Publish' }))

    const waiting = await screen.findByRole('button', { name: 'Uploading 50%' })
    expect(waiting).toBeDisabled()
    expect(pendingRecords()).toHaveLength(0)

    release()
    await waitFor(() => expect(pendingRecords()).toHaveLength(1))
    await waitFor(() => expect(box).toHaveValue(''))
    expect(screen.queryByRole('button', { name: /^Uploading/ })).toBeNull()
  })

  it('leaving while its files go up gives them back and makes no post', async () => {
    let release = () => {}
    holdFakeUploads(() => new Promise<void>((r) => (release = r)))
    const { unmount } = render(
      <Compose channels={useAuthStore.getState().myChannels} />,
    )
    const user = userEvent.setup()
    const box = await screen.findByPlaceholderText(
      'What are you thinking about?',
    )
    await user.click(box)
    await user.type(box, BODY)
    await user.upload(
      document.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['png bytes'], 'harbour.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Publish' }))
    await screen.findByRole('button', { name: 'Uploading 50%' })

    unmount()
    release()
    await waitFor(() => expect(fakeAbandoned).toHaveLength(1))
    expect(fakeUploads.size).toBe(0)
    expect(pendingRecords()).toHaveLength(0)
    expect(
      useToastStore
        .getState()
        .toasts.some((t) => t.message.startsWith("Couldn't publish")),
    ).toBe(false)
  })

  it('a refused publish keeps the draft', async () => {
    // A channel that is not this identity's: the Curator refuses it.
    render(
      <Compose
        channels={[
          {
            ...useAuthStore.getState().myChannels[0],
            channelID: 'not-mine',
          },
        ]}
      />,
    )
    const user = userEvent.setup()
    const box = await screen.findByPlaceholderText(
      'What are you thinking about?',
    )
    await user.click(box)
    await user.type(box, BODY)
    await user.click(screen.getByRole('button', { name: 'Publish' }))
    await waitFor(() =>
      expect(
        useToastStore
          .getState()
          .toasts.some((t) => t.message.startsWith("Couldn't publish")),
      ).toBe(true),
    )
    expect(pendingRecords()).toHaveLength(0)
    expect(box).toHaveValue(BODY)
  })
})
