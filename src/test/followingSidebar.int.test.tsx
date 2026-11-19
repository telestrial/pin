// What you follow and watch, as the sidebar lists it.
//
// A follow and a watch are separate settings entries, so the list holds both.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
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
vi.mock('../lib/visit', async () =>
  (await import('./fakeModules')).fakeVisitModule(),
)

import { Sidebar } from '../components/Sidebar'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import type { ChannelManifest } from '../core/types'
import { command } from '../lib/api'
import { makeLocatorReader } from '../lib/channelLocator'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import {
  didOfSync,
  fakeDocStore as docStore,
  publishInWorld,
} from './fakeModules'
import {
  createFakeApp,
  type FakeAccount,
  mountAs,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

const THEIR_APP_KEY = '33'.repeat(32)
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
let THEM = ''
let CHANNEL = ''

beforeAll(async () => {
  THEM = didOfSync(THEIR_APP_KEY)
  CHANNEL = await deriveChannelID(channelKeyFromBase64(KEY))
})

function publish() {
  publishInWorld(
    THEIR_APP_KEY,
    channelKeyFromBase64(KEY),
    JSON.stringify({
      version: 1,
      name: 'Their channel',
      description: 'theirs',
      authorPubkey: 'ed25519:aa',
      authorDidDht: THEM,
      publishedAt: '2026-09-01T00:00:00.000Z',
      visibility: 'public',
      comments: true,
      items: [],
    } as unknown as ChannelManifest),
  )
}

function sidebar() {
  return (
    <Sidebar
      onHome={() => {}}
      onCurate={() => {}}
      onSettings={() => {}}
      onCreate={() => {}}
      onOpenLink={() => {}}
      onSeeAll={() => {}}
      onChannelClick={() => {}}
    />
  )
}

describe('integration: what you follow and watch', () => {
  let me: FakeAccount
  let stop: () => void = () => {}
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
    useFeedStore.getState().setChannelReader(makeLocatorReader())
    publish()
    stop = await settingsFromCurator(me)
  })
  afterEach(() => {
    stop()
    cleanup()
  })

  it('lists a channel followed and not watched', async () => {
    await command({ verb: 'follow-channel', author: THEM, channelID: CHANNEL })
    await waitFor(() => expect(useAuthStore.getState().follows).toHaveLength(1))
    expect(useAuthStore.getState().subscriptions).toEqual([])

    render(sidebar())

    const list = await screen.findByRole('list', {
      name: 'Channels you follow or watch',
    })
    expect(list.textContent).toContain(CHANNEL.slice(0, 8))
  })

  it('names a watched channel by its manifest', async () => {
    await command({ verb: 'watch', author: THEM, channelKey: KEY })
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(1),
    )
    const [sub] = useAuthStore.getState().subscriptions
    await useFeedStore.getState().refreshChannel(sub)
    expect(useFeedStore.getState().manifests[CHANNEL]?.name).toBe(
      'Their channel',
    )

    render(sidebar())

    const list = await screen.findByRole('list', {
      name: 'Channels you follow or watch',
    })
    expect(list.textContent).toContain('Their channel')
  })
})
