// What you follow and watch, as the sidebar lists it and as a channel page keeps showing it.
//
// A follow and a watch are separate settings entries, and a channel page opened from the
// sidebar is told only the channel's id — its key comes from whatever relation you hold.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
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

import {
  directory_collection,
  sighting_channel_rkey,
  sighting_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ChannelView } from '../components/channel/ChannelView'
import { Sidebar } from '../components/Sidebar'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import type { ChannelManifest } from '../core/types'
import { command } from '../lib/api'
import { makeLocatorReader } from '../lib/channelLocator'
import { putRecord } from '../lib/docs'
import { useReading } from '../lib/hooks/useReading'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import {
  didOfSync,
  fakeDocStore as docStore,
  markChannelDeletedInWorld,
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

/** As the sidebar opens a channel: its id, no key, no author — with the read set kept
 *  current, which is what takes a channel out of the feed once nothing reads it. */
function Page() {
  useReading()
  return (
    <ChannelView
      authorHandle=""
      channelID={CHANNEL}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />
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

  it('names a followed channel its author dropped by its sighting, and says so', async () => {
    // A channel followed and not watched is read only while its author's directory lists
    // it, so one its author has deleted leaves the read set and the feed holds no manifest
    // for it. The sighting the Curator kept of it still knows its name, and was judged
    // gone when the directory stopped listing it (`sightings::judge_unadvertised`).
    await putRecord(
      sighting_collection(),
      sighting_channel_rkey(CHANNEL),
      new TextEncoder().encode(
        JSON.stringify({
          channelKey: KEY,
          name: 'Their channel',
          author: THEM,
          people: [],
          gone: { why: 'unadvertised', since: 1 },
        }),
      ),
    )
    await command({ verb: 'follow-channel', author: THEM, channelID: CHANNEL })
    await waitFor(() => expect(useAuthStore.getState().follows).toHaveLength(1))
    expect(useFeedStore.getState().manifests[CHANNEL]).toBeUndefined()

    render(sidebar())

    const list = await screen.findByRole('list', {
      name: 'Channels you follow or watch',
    })
    await waitFor(() => expect(list.textContent).toContain('Their channel'))
    expect(list.textContent).toContain('Unavailable')
    expect(list.textContent).not.toContain(CHANNEL.slice(0, 8))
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

  it('keeps showing a channel opened from the sidebar once it is unwatched', async () => {
    await command({ verb: 'watch', author: THEM, channelKey: KEY })
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(1),
    )
    render(<Page />)
    await screen.findByRole('heading', { name: 'Their channel' })

    await userEvent.click(
      await screen.findByRole('button', { name: 'Watching' }),
    )
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toEqual([]),
    )
    await waitFor(() =>
      expect(useFeedStore.getState().manifests[CHANNEL]).toBeUndefined(),
    )

    // Still the channel, read as one you are only looking at.
    await screen.findByRole('heading', { name: 'Their channel' })
    expect(screen.getByRole('button', { name: /Watch/ })).toBeTruthy()
  })

  it('never stops showing the channel while the unwatch lands', async () => {
    // Between the feed dropping the channel and the page's own read answering, the page
    // has to go on showing what it held — or it blanks to an id for a moment.
    await command({ verb: 'watch', author: THEM, channelKey: KEY })
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(1),
    )
    render(<Page />)
    await screen.findByRole('heading', { name: 'Their channel' })

    let blanked = false
    const observer = new MutationObserver(() => {
      if (!screen.queryByRole('heading', { name: 'Their channel' }))
        blanked = true
    })
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
    })
    await userEvent.click(
      await screen.findByRole('button', { name: 'Watching' }),
    )
    await waitFor(() =>
      expect(useFeedStore.getState().manifests[CHANNEL]).toBeUndefined(),
    )
    await screen.findByRole('button', { name: /Watch/ })
    await new Promise((r) => setTimeout(r, 100))
    observer.disconnect()

    expect(blanked).toBe(false)
  })

  it('lets go of what it held once the read answers', async () => {
    // The stand-in is for the moment the read is out, not a copy kept for good: a channel
    // its author has deleted since must not go on showing.
    await command({ verb: 'watch', author: THEM, channelKey: KEY })
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(1),
    )
    render(<Page />)
    await screen.findByRole('heading', { name: 'Their channel' })
    markChannelDeletedInWorld(channelKeyFromBase64(KEY))

    await userEvent.click(
      await screen.findByRole('button', { name: 'Watching' }),
    )

    await waitFor(() =>
      expect(
        screen.queryByRole('heading', { name: 'Their channel' }),
      ).toBeNull(),
    )
  })

  it('keeps showing a channel opened from the sidebar once it is unfollowed', async () => {
    // A followed channel is read with the key its author's directory lists, as the crawl
    // recorded it.
    await putRecord(
      directory_collection(),
      THEM,
      new TextEncoder().encode(
        JSON.stringify({
          profile: null,
          channels: [{ channelID: CHANNEL, key: KEY, name: 'Their channel' }],
          reach: [],
          follows: [],
          handleFollows: [],
        }),
      ),
    )
    await command({ verb: 'follow-channel', author: THEM, channelID: CHANNEL })
    await waitFor(() => expect(useAuthStore.getState().follows).toHaveLength(1))
    render(<Page />)
    await screen.findByRole('heading', { name: 'Their channel' })

    await userEvent.click(
      await screen.findByRole('button', { name: 'Following' }),
    )
    await waitFor(() => expect(useAuthStore.getState().follows).toEqual([]))
    await waitFor(() =>
      expect(useFeedStore.getState().manifests[CHANNEL]).toBeUndefined(),
    )

    await screen.findByRole('heading', { name: 'Their channel' })
  })
})
