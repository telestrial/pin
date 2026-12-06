// A channel being set up, and where its link lives once it is.
//
// Creating a channel is a Curator command: it answers the channelID at once, and the
// channel enters settings only once its manifest is published, because settings is what
// the identity loop advertises. So the sidebar draws a channel still being set up from the
// PENDING command, under the channelID the finished entry will take — which is what lets
// the create put you straight back where you were rather than holding you on a
// confirmation screen.
//
// And with that screen gone, the share link lives on the page of a channel you own.

import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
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
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { ChannelView } from '../components/channel/ChannelView'
import { PinSidebar } from '../components/pin/PinSidebar'
import { Sidebar } from '../components/Sidebar'
import { buildSubscribeURL } from '../core/channels'
import type { ChannelManifest, ChannelVisibility } from '../core/types'
import { command, type PendingCommand } from '../lib/api'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { usePendingStore, WAITING_ON_DEVICE } from '../stores/pending'
import { fakeDocStore as docStore, fakeProgress } from './fakeModules'
import {
  createFakeApp,
  mountAs,
  pendingWork,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const ME = 'did:dht:me'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'newchannel000001'

function creating(
  over: Partial<Extract<PendingCommand, { verb: 'create-channel' }>> = {},
): PendingCommand {
  return {
    verb: 'create-channel',
    id: 'c1',
    at: '2026-09-28T00:00:00.000Z',
    channelID: CHANNEL,
    name: 'Fresh voice',
    description: '',
    visibility: 'public',
    showOnProfile: true,
    createdAt: '2026-09-28T00:00:00.000Z',
    uploaded: false,
    ...over,
  }
}

function sidebar() {
  return render(
    <Sidebar
      onHome={() => {}}
      onCurate={() => {}}
      onSettings={() => {}}
      onCreate={() => {}}
      onOpenLink={() => {}}
      onSeeAll={() => {}}
      onChannelClick={() => {}}
    />,
  )
}

function yourChannels() {
  return within(screen.getByRole('list', { name: 'Your channels' }))
}

describe('integration: a channel being set up', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    for (const k of Object.keys(fakeProgress)) delete fakeProgress[k]
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useAuthStore.setState({ myChannels: [], subscriptions: [], follows: [] })
  })
  afterEach(cleanup)

  it('appears in your channels the moment it is accepted', () => {
    usePendingStore.getState().apply([creating()])

    sidebar()

    const list = yourChannels()
    expect(list.getByText('Fresh voice')).toBeInTheDocument()
    expect(list.getByText('Setting up…')).toBeInTheDocument()
  })

  it('reports its images uploading with their progress', async () => {
    fakeProgress.c1 = [3, 6]
    usePendingStore
      .getState()
      .apply([creating({ avatar: { stagedID: 's1', mimeType: 'image/png' } })])

    sidebar()

    expect(
      await yourChannels().findByText('Uploading · 50%'),
    ).toBeInTheDocument()
  })

  it('says it is retrying while a step fails, with the reason on hover', () => {
    usePendingStore
      .getState()
      .apply([creating({ lastError: 'Sia is not reachable' })])

    sidebar()

    const status = yourChannels().getByText("Couldn't set up yet — retrying")
    expect(status).toHaveAttribute('title', 'Sia is not reachable')
  })

  it('says when it waits on the device holding its images', () => {
    usePendingStore.getState().apply([
      creating({
        avatar: { stagedID: 's1', mimeType: 'image/png' },
        lastError: WAITING_ON_DEVICE,
      }),
    ])

    sidebar()

    expect(
      yourChannels().getByText('Waiting on the device that has its images'),
    ).toBeInTheDocument()
  })

  it('offers a cancel until its manifest is committed, and the cancel reaches the Curator', async () => {
    const me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me.test',
    })
    mountAs(me)
    await restoredAs(me)
    useAuthStore.setState({ myChannels: [] })
    await command({
      verb: 'create-channel',
      name: 'Fresh voice',
      visibility: 'public',
      showOnProfile: true,
    })
    const stop = keepPendingCurrent(me.appKeyHex)
    try {
      sidebar()
      await userEvent.click(
        await screen.findByRole('button', {
          name: 'Cancel setting up Fresh voice',
        }),
      )
      await waitFor(() => {
        const [record] = [...docStore.entries()]
          .filter(([k]) => k.startsWith('pending/'))
          .map(([, v]) => JSON.parse(new TextDecoder().decode(v)))
        expect(record.cancelled).toBe(true)
      })
      expect(pendingWork()).toHaveLength(1)
    } finally {
      stop()
    }
  })

  it('offers no cancel once its manifest is committed', () => {
    usePendingStore.getState().apply([creating({ committed: true })])

    sidebar()

    expect(yourChannels().getByText('Fresh voice')).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Cancel setting up Fresh voice' }),
    ).toBeNull()
  })

  it('gives way to the real entry under the same channelID', () => {
    // The channel is recorded before the pending command is dropped, so for a moment both
    // exist. One row, and it is the real one.
    usePendingStore.getState().apply([creating({ committed: true })])
    useAuthStore.setState({
      myChannels: [
        {
          channelID: CHANNEL,
          channelKey: KEY,
          name: 'Fresh voice',
          createdAt: '2026-09-28T00:00:01.000Z',
          visibility: 'public',
        },
      ],
    })

    sidebar()

    const list = yourChannels()
    expect(list.getAllByText('Fresh voice')).toHaveLength(1)
    expect(list.queryByText('Setting up…')).toBeNull()
  })
})

describe('integration: the in-flight list leaves a create to the sidebar', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('lists other commands and not a channel being created', () => {
    // The channel's row in the Channels list is where it is shown, cancel included;
    // showing it in the right sidebar too would be the same fact twice.
    usePendingStore.getState().apply([
      {
        verb: 'delete-post',
        id: 'd1',
        at: '2026-09-28T00:00:00.000Z',
        channelID: 'other',
        publishedAt: '2026-09-27T00:00:00.000Z',
      },
      creating(),
    ])

    render(<PinSidebar />)

    const queue = within(screen.getByRole('list', { name: 'Upload queue' }))
    expect(queue.getByText('Deleting a post')).toBeInTheDocument()
    expect(queue.getAllByRole('listitem')).toHaveLength(1)
  })
})

describe('integration: a channel edit in flight', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  const edit = (committed: boolean): PendingCommand => ({
    verb: 'edit-channel',
    id: 'e1',
    at: '2026-09-28T00:00:00.000Z',
    channelID: CHANNEL,
    name: 'Renamed',
    uploaded: true,
    committed,
  })

  it('can be cancelled until its manifest is committed', () => {
    usePendingStore.getState().apply([edit(false)])
    render(<PinSidebar />)
    expect(screen.getByText('Saving a channel')).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Cancel saving a channel' }),
    ).toBeInTheDocument()
  })

  it('offers no cancel once committed', () => {
    usePendingStore.getState().apply([edit(true)])
    render(<PinSidebar />)
    expect(screen.getByText('Saving a channel')).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Cancel saving a channel' }),
    ).toBeNull()
  })
})

describe('integration: the link to a channel you own', () => {
  const writeText = vi.fn<(text: string) => Promise<void>>()

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    writeText.mockReset().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    })
  })
  afterEach(cleanup)

  function owning(visibility: ChannelVisibility) {
    useAuthStore.setState({
      myDidDht: ME,
      myChannels: [
        {
          channelID: CHANNEL,
          channelKey: KEY,
          name: 'Fresh voice',
          createdAt: '2026-09-28T00:00:00.000Z',
          visibility,
        },
      ],
    })
    useFeedStore.setState({
      manifests: {
        [CHANNEL]: {
          version: 1,
          name: 'Fresh voice',
          description: '',
          authorPubkey: 'ed25519:aa',
          authorDidDht: ME,
          publishedAt: '2026-09-28T00:00:00.000Z',
          visibility,
          items: [],
        } as ChannelManifest,
      },
    })
  }

  function view() {
    return render(
      <ChannelView
        authorHandle=""
        channelID={CHANNEL}
        onItemClick={() => {}}
        onChannelClick={() => {}}
        onHandleClick={() => {}}
        onEdit={() => {}}
        onUnpin={() => {}}
        onBack={() => {}}
        sidebar={null}
        rightSidebar={null}
      />,
    )
  }

  it.each(['public', 'secret'] as const)(
    'copies the link to an owned %s channel',
    async (visibility) => {
      // Unlisted is the case that needs it most: no directory names the channel, so the
      // link is the only way anybody gets in.
      owning(visibility)

      view()

      await userEvent.click(await screen.findByRole('button', { name: 'More' }))
      await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }))
      expect(writeText).toHaveBeenCalledWith(buildSubscribeURL(ME, KEY))
    },
  )
})
