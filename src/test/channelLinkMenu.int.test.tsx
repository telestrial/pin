// The ⋯ on a channel page: on your own channel, edit, copy link and delete; on somebody
// else's public or private channel, Copy link beside the mute and block items (the
// profile's is in ownDirectory.int). Never on somebody else's Secret channel, whose link is the
// invitation.

import { cleanup, render, screen } from '@testing-library/react'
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
vi.mock('../lib/moderation', () => ({
  setModeration: async () => true,
  readModeration: async () => ({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  }),
  moderationCollections: async () => ['block'],
}))

import { ChannelView } from '../components/channel/ChannelView'
import { buildSubscribeURL } from '../core/channels'
import type { ChannelManifest, ChannelVisibility } from '../core/types'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const ME = 'did:dht:me'
const DAVE = 'did:dht:dave'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'channel000000001'
const writeText = vi.fn()

function manifest(author: string, visibility: ChannelVisibility) {
  return {
    version: 1,
    name: 'A voice',
    description: '',
    authorPubkey: 'ed25519:aa',
    authorDidDht: author,
    publishedAt: '2026-09-28T00:00:00.000Z',
    visibility,
    items: [],
  } as ChannelManifest
}

const more = () => screen.findByRole('button', { name: 'More' })

describe('integration: the ⋯ on a channel page and a profile', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useAuthStore.setState({ myDidDht: ME })
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    writeText.mockReset().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    })
  })
  afterEach(cleanup)

  function view(own: { onEdit?: () => void; onUnpin?: () => void } = {}) {
    return render(
      <ChannelView
        authorHandle=""
        channelID={CHANNEL}
        onItemClick={() => {}}
        onChannelClick={() => {}}
        onHandleClick={() => {}}
        onEdit={own.onEdit}
        onUnpin={own.onUnpin}
        onBack={() => {}}
        sidebar={null}
        rightSidebar={null}
      />,
    )
  }

  it('puts edit, copy link and delete in the ⋯ on your own channel', async () => {
    useAuthStore.setState({
      myChannels: [
        {
          channelID: CHANNEL,
          channelKey: KEY,
          name: 'A voice',
          createdAt: '2026-09-28T00:00:00.000Z',
          visibility: 'public',
        },
      ],
    })
    useFeedStore.setState({ manifests: { [CHANNEL]: manifest(ME, 'public') } })
    const onEdit = vi.fn()
    const onUnpin = vi.fn()
    view({ onEdit, onUnpin })

    // Edit channel and Copy link are no longer buttons on the page.
    expect(screen.queryByRole('button', { name: 'Edit channel' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Copy link' })).toBeNull()

    await userEvent.click(await more())
    await userEvent.click(
      screen.getByRole('menuitem', { name: 'Edit channel' }),
    )
    expect(onEdit).toHaveBeenCalledOnce()

    await userEvent.click(await more())
    await userEvent.click(
      screen.getByRole('menuitem', { name: 'Delete channel' }),
    )
    expect(onUnpin).toHaveBeenCalledOnce()
  })

  function watching(visibility: ChannelVisibility) {
    useAuthStore.setState({
      subscriptions: [
        {
          authorHandle: '',
          authorDID: '',
          didDht: DAVE,
          channelID: CHANNEL,
          channelKey: KEY,
          addedAt: '2026-09-01T00:00:00.000Z',
        },
      ],
    })
    useFeedStore.setState({
      manifests: { [CHANNEL]: manifest(DAVE, visibility) },
    })
  }

  it.each(['public', 'private'] as const)(
    'copies the link to somebody else’s %s channel',
    async (visibility) => {
      watching(visibility)
      view()
      await userEvent.click(await more())
      await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }))
      expect(writeText).toHaveBeenCalledWith(buildSubscribeURL(DAVE, KEY))
    },
  )

  it('offers no link to somebody else’s Secret channel', async () => {
    watching('secret')
    view()
    await userEvent.click(await more())
    expect(
      screen.getByRole('menuitem', { name: /^Block @/ }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'Copy link' })).toBeNull()
  })
})
