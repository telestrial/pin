// A channel whose author has gone offline, opened again.
//
// The pointer expires about two hours after its author's last instance stops re-signing it,
// while the manifest it named stays on Sia. A channel this identity has read before is then
// read from the URL it read it from, and the page says that is what it is showing. The order
// is Rust's (`pin_curator::ladder::decide`, through `ladder_decide` in the fake visit); these
// check the page's half, end to end over the fake network.

import { cleanup, render, screen } from '@testing-library/react'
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

import { ChannelView } from '../components/channel/ChannelView'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import type { ChannelManifest } from '../core/types'
import { warmChannelConversations } from '../lib/channelConversations'
import {
  makeCachingLocatorReader,
  resolveChannelProfile,
  resolveChannelViaLocator,
} from '../lib/channelLocator'
import { warmChannelTallies } from '../lib/channelTallies'
import { visitChannel } from '../lib/visit'
import {
  didOfSync,
  fakeDocStore as docStore,
  expireChannelPointer,
  expireFakeConversations,
  expireFakeTallies,
  fakeChannelLocatorNativeModule,
  getCurrentWorld,
  publishFakeConversations,
  publishFakeDirectory,
  publishFakeTallies,
  publishInWorld,
  unanswerChannelPointer,
} from './fakeModules'
import {
  createFakeApp,
  type FakeAccount,
  mountAs,
  resetAllStores,
} from './setupFakeApp'

const MY_APP_KEY = '44'.repeat(32)

const THEIR_APP_KEY = '33'.repeat(32)
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const HELD_NOTICE = /Couldn’t reach the author\. Showing what you last read/

let THEM = ''
let CHANNEL = ''
beforeAll(async () => {
  THEM = didOfSync(THEIR_APP_KEY)
  CHANNEL = await deriveChannelID(channelKeyFromBase64(KEY))
})

function publish() {
  return publishInWorld(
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

function view() {
  return render(
    <ChannelView
      authorHandle={THEM}
      authorDid={THEM}
      channelID={CHANNEL}
      channelKey={KEY}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
}

/** Open the channel once, so a sighting holds the URL it was read from. */
async function openOnce() {
  view()
  await screen.findByRole('heading', { name: 'Their channel' })
  expect(screen.queryByText(HELD_NOTICE)).toBeNull()
  cleanup()
}

describe('integration: a channel whose author has gone offline', () => {
  let me: FakeAccount
  let published: ReturnType<typeof publish>
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
    published = publish()
  })
  afterEach(() => {
    cleanup()
    vi.useRealTimers()
  })

  // The two verdicts a visit infers rather than reads (`pin_curator::gone`), each needing two
  // reads far enough apart, through Rust's own rule (`channel_visit_miss` in the fake visit).
  it('says a channel is no longer available when its pointer is absent twice, a keep-alive apart, while its author runs without it', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-12T10:00:00Z'))
    await publishFakeDirectory(THEM, { channels: [] })
    await openOnce()
    expireChannelPointer(channelKeyFromBase64(KEY))

    vi.setSystemTime(new Date('2026-11-12T10:10:00Z'))
    view()
    await screen.findByRole('heading', { name: 'Their channel' })
    expect(screen.getByText(HELD_NOTICE)).toBeInTheDocument()
    cleanup()

    vi.setSystemTime(new Date('2026-11-12T10:40:00Z'))
    view()
    expect(
      await screen.findByText('This channel is no longer available.'),
    ).toBeInTheDocument()
  })

  it('says a channel is no longer available when its current pointer names a missing object an hour apart', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-12T10:00:00Z'))
    await openOnce()
    getCurrentWorld().objects.delete(published.objectId)

    vi.setSystemTime(new Date('2026-11-12T10:10:00Z'))
    view()
    expect(
      await screen.findByText('Couldn’t reach this channel right now.'),
    ).toBeInTheDocument()
    cleanup()

    vi.setSystemTime(new Date('2026-11-12T11:10:00Z'))
    view()
    expect(
      await screen.findByText('This channel is no longer available.'),
    ).toBeInTheDocument()
  })

  it('shows what was read last when the pointer has expired, and says so', async () => {
    await openOnce()
    expireChannelPointer(channelKeyFromBase64(KEY))

    view()
    expect(
      await screen.findByRole('heading', { name: 'Their channel' }),
    ).toBeInTheDocument()
    expect(screen.getByText(HELD_NOTICE)).toBeInTheDocument()
  })

  it('shows what was read last when nobody answers', async () => {
    await openOnce()
    unanswerChannelPointer(channelKeyFromBase64(KEY))

    view()
    await screen.findByRole('heading', { name: 'Their channel' })
    expect(screen.getByText(HELD_NOTICE)).toBeInTheDocument()
    expect(
      screen.queryByText('Couldn’t reach this channel right now.'),
    ).toBeNull()
  })

  it('says a channel never read could not be reached when nobody answers', async () => {
    unanswerChannelPointer(channelKeyFromBase64(KEY))

    view()
    expect(
      await screen.findByText('Couldn’t reach this channel right now.'),
    ).toBeInTheDocument()
  })

  it('reads a channel read before from the URL it was read from, for every reader of K', async () => {
    await openOnce()
    expireChannelPointer(channelKeyFromBase64(KEY))

    // Profile cards, portals and invitations read through these.
    expect((await resolveChannelViaLocator(KEY, THEM))?.name).toBe(
      'Their channel',
    )
    expect((await resolveChannelProfile(KEY, THEM))?.name).toBe('Their channel')
  })

  it('does not cache a held read as the channel it is now', async () => {
    await openOnce()
    expireChannelPointer(channelKeyFromBase64(KEY))

    const read = makeCachingLocatorReader(MY_APP_KEY, new Set())
    expect((await read(THEM, CHANNEL, KEY, true)).name).toBe('Their channel')
    await new Promise((r) => setTimeout(r, 0))
    expect(docStore.has(`sub/${CHANNEL}`)).toBe(false)
  })

  it('caches a fresh read', async () => {
    const read = makeCachingLocatorReader(MY_APP_KEY, new Set())
    await read(THEM, CHANNEL, KEY, true)
    await vi.waitFor(() => expect(docStore.has(`sub/${CHANNEL}`)).toBe(true))
  })

  it('shows the counts read last when the tallies pointer has expired', async () => {
    const counts = { 'subject-1': { kinds: { like: { count: 2 } } } }
    publishFakeTallies(THEIR_APP_KEY, channelKeyFromBase64(KEY), counts)
    const first = await visitChannel(me.appKeyHex, KEY, THEM)
    expect(first.kind === 'read' && first.tallies).toEqual(counts)

    expireFakeTallies(channelKeyFromBase64(KEY))
    const held = await visitChannel(me.appKeyHex, KEY, THEM)
    expect(held.kind === 'read' && held.tallies).toEqual(counts)
  })

  it('does not cache counts read from a held tallies URL', async () => {
    const counts = { 'subject-1': { kinds: { like: { count: 2 } } } }
    publishFakeTallies(THEIR_APP_KEY, channelKeyFromBase64(KEY), counts)
    await visitChannel(me.appKeyHex, KEY, THEM)
    const cached = () =>
      [...docStore.keys()].filter((k) => k.startsWith('tally/'))

    expireFakeTallies(channelKeyFromBase64(KEY))
    await warmChannelTallies(me.appKeyHex, CHANNEL, KEY, THEM)
    expect(cached()).toEqual([])

    publishFakeTallies(THEIR_APP_KEY, channelKeyFromBase64(KEY), counts)
    await warmChannelTallies(me.appKeyHex, CHANNEL, KEY, THEM)
    expect(cached()).toHaveLength(1)
  })

  it('shows the comments read last when the conversations pointer has expired', async () => {
    const words = {
      'subject-1': {
        comments: [],
        updatedAt: '2026-09-01T00:00:00Z',
        withheld: [],
      },
    }
    publishFakeConversations(THEIR_APP_KEY, channelKeyFromBase64(KEY), words)
    const first = await visitChannel(me.appKeyHex, KEY, THEM)
    expect(first.kind === 'read' && first.conversations).toEqual(words)

    expireFakeConversations(channelKeyFromBase64(KEY))
    const held = await visitChannel(me.appKeyHex, KEY, THEM)
    expect(held.kind === 'read' && held.conversations).toEqual(words)
  })

  it('does not cache comments read from a held conversations URL', async () => {
    const words = {
      'subject-1': {
        comments: [],
        updatedAt: '2026-09-01T00:00:00Z',
        withheld: [],
      },
    }
    publishFakeConversations(THEIR_APP_KEY, channelKeyFromBase64(KEY), words)
    await visitChannel(me.appKeyHex, KEY, THEM)
    const cached = () =>
      [...docStore.keys()].filter((k) => k.startsWith('thread/'))
    const warm = () =>
      warmChannelConversations(me.appKeyHex, CHANNEL, KEY, THEM, {
        conversations: true,
      })

    expireFakeConversations(channelKeyFromBase64(KEY))
    await warm()
    expect(cached()).toEqual([])

    publishFakeConversations(THEIR_APP_KEY, channelKeyFromBase64(KEY), words)
    await warm()
    expect(cached()).toHaveLength(1)
  })

  it('says a deleted channel was deleted, whatever was read before', async () => {
    await openOnce()
    await fakeChannelLocatorNativeModule().markChannelDeleted(
      channelKeyFromBase64(KEY),
    )

    view()
    expect(
      await screen.findByText('This channel was deleted.'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('heading')).toBeNull()
  })
})
