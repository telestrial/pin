// A post or comment page opened from a channel this identity does not read visits the
// channel, which is what records the sighting the comment gate answers from.
//
// The reading is the fake network's and what gets recorded is Rust's own rule
// (`channel_sighting_after`), so these check the page's half: that a page landing visits,
// that K is found through the author's directory, and that a channel already held is not
// visited.

import { cleanup, renderHook, waitFor } from '@testing-library/react'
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

import {
  directory_collection,
  sighting_channel_rkey,
  sighting_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import { DIRECTORY_DOC_VERSION } from '../core/identityDoc'
import type { ChannelManifest } from '../core/types'
import { useChannelVisit } from '../lib/hooks/useChannelVisit'
import { useFeedStore } from '../stores/feed'
import {
  didOfSync,
  fakeDocStore as docStore,
  publishFakeConversations,
  publishFakeDirectory,
  publishInWorld,
} from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const THEIR_APP_KEY = '22'.repeat(32)
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const COMMENTER = 'did:dht:commenter'

let THEM = ''
let CHANNEL = ''
beforeAll(async () => {
  THEM = didOfSync(THEIR_APP_KEY)
  CHANNEL = await deriveChannelID(channelKeyFromBase64(KEY))
})

function manifest(): ChannelManifest {
  return {
    version: 1,
    name: 'Their channel',
    description: 'theirs',
    authorPubkey: 'ed25519:aa',
    authorDidDht: THEM,
    publishedAt: '2026-09-01T00:00:00.000Z',
    visibility: 'public',
    comments: true,
    items: [],
  } as ChannelManifest
}

/** Their channel and its one comment, on the fake network. */
function publishChannel() {
  publishInWorld(
    THEIR_APP_KEY,
    channelKeyFromBase64(KEY),
    JSON.stringify(manifest()),
  )
  publishFakeConversations(THEIR_APP_KEY, channelKeyFromBase64(KEY), {
    'subject-1': {
      comments: [
        {
          kind: 'comment',
          actor: COMMENTER,
          subject: 'subject-1',
          version: 'v',
          createdAt: '2026-09-02T00:00:00.000Z',
          sig: 'sig',
          body: 'hi',
        },
      ],
      updatedAt: '2026-09-02T00:00:01.000Z',
      withheld: [],
    },
  })
}

const advertised = () => [
  { channelID: CHANNEL, key: KEY, name: 'Their channel' },
]

/** What the crawl recorded of them: their directory, naming the channel and its K. */
function holdDirectory() {
  docStore.set(
    `${directory_collection()}/${THEM}`,
    new TextEncoder().encode(
      JSON.stringify({
        tier: 'full',
        profile: { username: 'them' },
        channels: advertised(),
        reach: [],
        follows: [],
        handleFollows: [],
        url: 'sia://held',
        epoch: 1,
        seenAt: '2026-09-01T12:00:00.000Z',
      }),
    ),
  )
}

function sighting(): {
  comments?: boolean
  people: { did: string; how: string[] }[]
} | null {
  const held = docStore.get(
    `${sighting_collection()}/${sighting_channel_rkey(CHANNEL)}`,
  )
  return held ? JSON.parse(new TextDecoder().decode(held)) : null
}

describe('integration: a page landing on a channel this identity does not read', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    publishChannel()
  })
  afterEach(cleanup)

  it('visits the channel with the K its author advertises, and records who it names', async () => {
    holdDirectory()
    renderHook(() => useChannelVisit(CHANNEL, THEM))

    await waitFor(() => expect(sighting()).not.toBeNull())
    const seen = sighting()!
    expect(seen.comments).toBe(true)
    expect(seen.people.map((p) => p.did).sort()).toEqual(
      [COMMENTER, THEM].sort(),
    )
  })

  it('reads the author first when nothing is recorded of them', async () => {
    await publishFakeDirectory(THEM, {
      version: DIRECTORY_DOC_VERSION,
      profile: { username: 'them' },
      channels: advertised(),
      follows: [],
      handleFollows: [],
      updatedAt: new Date().toISOString(),
    })
    renderHook(() => useChannelVisit(CHANNEL, THEM))

    await waitFor(() => expect(sighting()).not.toBeNull())
    expect(docStore.has(`${directory_collection()}/${THEM}`)).toBe(true)
  })

  it('does not visit a channel this identity already reads', async () => {
    holdDirectory()
    useFeedStore.setState({ manifests: { [CHANNEL]: manifest() } })
    renderHook(() => useChannelVisit(CHANNEL, THEM))

    // Given the time a visit takes to land in the others, nothing lands here.
    await new Promise((r) => setTimeout(r, 200))
    expect(sighting()).toBeNull()
  })
})
