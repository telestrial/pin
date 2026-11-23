// Publishing a post, as the screen sees it.
//
// A post is a Curator command: its picked files are staged on this device, `publish-post`
// names them and is accepted at once with the post's moment, and the pending loop uploads
// and commits in the background (`pin_curator::pending`, tested there). What this tier owns
// is the screen's half: while its files upload the post is the sidebar's, with a progress
// bar; once they are up it is a row marked as publishing, with them; and it becomes the
// real post when its channel's record holds it — whichever instance committed it.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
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
vi.mock('../lib/people', () => ({ mentionCandidates: async () => [] }))

import { Compose } from '../components/Compose'
import { Home, type View } from '../components/Home'
import { HomeFeed } from '../components/HomeFeed'
import { PinSidebar } from '../components/pin/PinSidebar'
import { appendItemToChannel, buildItemRef, editItem } from '../core/channels'
import { commitChannelManifest } from '../lib/channelLocator'
import { followOwnManifests } from '../lib/hooks/useOwnManifests'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { usePendingStore } from '../stores/pending'
import { useToastStore } from '../stores/toast'
import {
  fakeDocStore as docStore,
  FAKE_STAGING_DEVICE,
  fakeDocsModule,
  fakeProgress,
  fakeStaged,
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
async function curatorCommits(publishedAt: string, body = BODY) {
  const item = await postItem(publishedAt, body)
  const manifest = await appendItemToChannel(
    await loadChannelManifest(me, channel),
    item,
  )
  await commitChannelManifest(me.appKeyHex, channel.channelKey, manifest)
  return item
}

async function postItem(publishedAt: string, body: string) {
  const bytes = new TextEncoder().encode(body)
  return {
    ...(await buildItemRef(await me.client.uploadItem(bytes), {
      type: 'text',
      title: '',
      summary: body,
      mimeType: 'text/markdown',
      bytes,
    })),
    publishedAt,
  }
}

describe('integration: publishing a post', () => {
  beforeEach(async () => {
    resetAllStores()
    usePendingStore.setState({ commands: [] })
    fakeStaged.clear()
    for (const id of Object.keys(fakeProgress)) delete fakeProgress[id]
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

  it('is in flight while its file uploads, a publishing row once it is up, then the post', async () => {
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
    await user.upload(
      document.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['png bytes'], 'harbour.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Publish' }))

    // Accepted: the file staged here, the record naming it and this device.
    await waitFor(() => expect(pendingRecords()).toHaveLength(1))
    const { work } = pendingRecords()[0].value as {
      work: {
        verb: string
        body: string
        device: string
        publishedAt: string
        files: { from: string; stagedID: string; filename: string }[]
      }
    }
    expect(work.verb).toBe('publish-post')
    expect(work.body).toBe(BODY)
    expect(work.device).toBe(FAKE_STAGING_DEVICE)
    expect(work.files).toHaveLength(1)
    expect(work.files[0]).toMatchObject({
      from: 'staged',
      filename: 'harbour.png',
    })
    expect(
      new TextDecoder().decode(fakeStaged.get(work.files[0].stagedID)),
    ).toBe('png bytes')

    // In flight, with how far along this device's upload is; not in the feed while its
    // file is still to go up.
    expect(await screen.findByText('Publishing a post')).toBeInTheDocument()
    expect(box).toHaveValue('')
    const { id } = usePendingStore.getState().commands[0]
    fakeProgress[id] = [15, 30]
    expect(await screen.findByText('Uploading 50%')).toBeInTheDocument()
    expect(
      screen.getByRole('progressbar', { name: 'Publishing a post' }),
    ).toHaveAttribute('aria-valuenow', '50')
    expect(screen.queryByText(BODY)).toBeNull()

    // The Curator records the upload: the post joins the feed, with its file.
    const photo = new TextEncoder().encode('png bytes')
    const words = new TextEncoder().encode(BODY)
    const uploadedPhoto = await me.client.uploadItem(photo)
    const item = {
      ...(await buildItemRef(await me.client.uploadItem(words), {
        type: 'text',
        title: '',
        summary: BODY,
        mimeType: 'text/markdown',
        bytes: words,
      })),
      publishedAt: work.publishedAt,
      attachments: [
        {
          url: uploadedPhoto.itemURL,
          mimeType: 'image/png',
          filename: 'harbour.png',
          byteSize: photo.length,
          contentHash: uploadedPhoto.contentHash,
          objectID: uploadedPhoto.id,
        },
      ],
    }
    const record = pendingRecords()[0]
    await fakeDocsModule().putRecord(
      'pending',
      record.key.slice('pending/'.length),
      new TextEncoder().encode(
        JSON.stringify({
          ...record.value,
          work: { ...(record.value.work as object), item },
        }),
      ),
    )
    delete fakeProgress[id]
    expect(await screen.findByText(BODY)).toBeInTheDocument()
    expect(screen.getByText('Publishing…')).toBeInTheDocument()
    expect(await screen.findByAltText('harbour.png')).toBeInTheDocument()
    expect(screen.getByText('Adding it to its channel…')).toBeInTheDocument()
    expect(screen.queryByRole('progressbar')).toBeNull()

    // The Curator commits; the row is the post now, though the record is still there.
    await curatorCommits(work.publishedAt)
    await waitFor(() => expect(screen.queryByText('Publishing…')).toBeNull())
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

  it('an edit names the files it keeps and stages the new ones, and is in flight as a save', async () => {
    const kept = {
      url: 'sia://kept',
      mimeType: 'image/png',
      filename: 'kept.png',
      byteSize: 4,
      contentHash: 'hash-kept',
      objectID: 'kept',
    }
    const item = {
      id: 'body',
      itemURL: 'sia://body',
      type: 'text' as const,
      title: '',
      summary: BODY,
      mimeType: 'text/markdown',
      byteSize: BODY.length,
      publishedAt: '2026-11-01T00:00:00.000Z',
      attachments: [kept],
    }
    const onCancel = vi.fn()
    render(
      <>
        <Compose
          channels={useAuthStore.getState().myChannels}
          editing={{ item, channelID: channel.channelID, onCancel }}
        />
        <PinSidebar />
      </>,
    )
    const user = userEvent.setup()
    const box = await screen.findByDisplayValue(BODY)
    await user.type(box, ', fixed')
    await user.upload(
      document.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['new bytes'], 'new.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Save' }))

    await waitFor(() => expect(pendingRecords()).toHaveLength(1))
    const { work } = pendingRecords()[0].value as {
      work: Record<string, unknown> & {
        files: { from: string; stagedID?: string }[]
      }
    }
    expect(work).toMatchObject({
      verb: 'edit-post',
      channelID: channel.channelID,
      publishedAt: item.publishedAt,
      body: `${BODY}, fixed`,
      device: FAKE_STAGING_DEVICE,
    })
    expect(work.files).toEqual([
      { from: 'held', ...kept },
      expect.objectContaining({ from: 'staged', filename: 'new.png' }),
    ])
    expect(
      new TextDecoder().decode(
        fakeStaged.get(work.files[1].stagedID as string),
      ),
    ).toBe('new bytes')
    expect(onCancel).toHaveBeenCalled()
    expect(await screen.findByText('Saving a post')).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Cancel saving a post' }),
    ).toBeInTheDocument()
  })

  it("a post's own page shows the edit once its channel's record holds it", async () => {
    const publishedAt = '2026-11-01T00:00:00.000Z'
    const original = await curatorCommits(publishedAt)
    const view: View = {
      kind: 'reading',
      entry: {
        item: original,
        channel: {
          authorHandle: '',
          authorDidDht: me.didDht,
          channelID: channel.channelID,
          name: 'Mine',
        },
      },
      returnTo: { kind: 'idle' },
    }
    function Page() {
      const [v, setV] = useState<View>(view)
      return <Home view={v} setView={setV} />
    }
    render(<Page />)
    await waitFor(() =>
      expect(screen.getAllByText(BODY).length).toBeGreaterThan(0),
    )

    // What the pending loop ends an edit with: the same moment, new words.
    const edited = await editItem(
      await loadChannelManifest(me, channel),
      original.id,
      await postItem(publishedAt, `${BODY}, fixed`),
    )
    await commitChannelManifest(
      me.appKeyHex,
      channel.channelKey,
      edited.manifest,
    )

    await waitFor(() =>
      expect(screen.getAllByText(`${BODY}, fixed`).length).toBeGreaterThan(0),
    )
  })
})
