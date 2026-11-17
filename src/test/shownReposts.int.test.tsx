// Reposts on the pages the feed does not hold.
//
// Home's reposts resolve because the feed store holds every manifest it reads, and the
// resolution pass walks those. A channel only browsed, or the channels on a profile, are
// not in the store — so until the page told the pass what it was showing, their reposts
// never resolved and the page showed nothing where Home showed the post. These run the real
// resolution hook beside each page and look for the repost on screen.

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
import { HandleDirectory } from '../components/HandleDirectory'
import { channelKeyFromBase64 } from '../core/crypto'
import { DIRECTORY_DOC_VERSION } from '../core/identityDoc'
import type {
  ChannelManifest,
  ItemRef,
  OwnedChannel,
  RepostRef,
} from '../core/types'
import { usePortalResolution } from '../lib/hooks/usePortalResolution'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import {
  didOfSync,
  fakeDocStore as docStore,
  publishFakeDirectory,
  publishInWorld,
  sealAsAuthor,
} from './fakeModules'
import {
  appKeyFor,
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  mountAs,
  publishTextPost,
  resetAllStores,
} from './setupFakeApp'

/** The AppKey the reposting channel is sealed under, when it is somebody else's. */
const THEIR_APP_KEY = '22'.repeat(32)
const MY_APP_KEY = appKeyFor('did:plc:me')
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'theirchannel0001'

let THEM = ''
let ME = ''
beforeAll(() => {
  THEM = didOfSync(THEIR_APP_KEY)
  ME = didOfSync(MY_APP_KEY)
})

/** The resolution pass App mounts, beside the page under test. */
function Resolving() {
  usePortalResolution()
  return null
}

/** A source author with one advertised channel holding one post: what gets reposted. */
async function somethingWorthReposting(source: FakeAccount) {
  const channel = await authorCreateChannel(source, { name: 'Source channel' })
  const item = await publishTextPost(source, channel, 'worth circulating')
  await publishFakeDirectory(source.didDht, {
    version: DIRECTORY_DOC_VERSION,
    profile: null,
    channels: [
      {
        channelID: channel.channelID,
        key: channel.channelKey,
        name: 'Source channel',
      },
    ],
    follows: [],
    handleFollows: [],
    updatedAt: new Date().toISOString(),
  })
  const repost: RepostRef = {
    didDht: source.didDht,
    channelID: channel.channelID,
    publishedAt: item.publishedAt,
    repostedAt: '2026-09-03T00:00:00.000Z',
  }
  return repost
}

function manifest(
  author: string,
  reposts: RepostRef[],
  items: ItemRef[] = [],
): ChannelManifest {
  return {
    version: 1,
    name: 'Reposting channel',
    description: '',
    authorPubkey: 'ed25519:aa',
    authorDidDht: author,
    publishedAt: '2026-09-01T00:00:00.000Z',
    visibility: 'public',
    items,
    reposts,
  } as ChannelManifest
}

describe('integration: reposts on pages the feed does not hold', () => {
  let app: ReturnType<typeof createFakeApp>

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    app = createFakeApp()
  })
  afterEach(cleanup)

  it('resolves a browsed channel’s reposts', async () => {
    const repost = await somethingWorthReposting(
      app.createAccount({ did: 'did:src', handle: 'src' }),
    )
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(manifest(THEM, [repost])),
    )
    mountAs(app.createAccount({ did: 'did:plc:me', handle: 'me.test' }))

    const page = render(
      <>
        <Resolving />
        <ChannelView
          authorHandle=""
          channelID={CHANNEL}
          channelKey={KEY}
          authorDid={THEM}
          onItemClick={() => {}}
          onChannelClick={() => {}}
          onHandleClick={() => {}}
          onBack={() => {}}
          sidebar={null}
          rightSidebar={null}
        />
      </>,
    )

    await waitFor(() =>
      expect(screen.getByText('worth circulating')).toBeInTheDocument(),
    )
    expect(screen.getByText('Reposted by')).toBeInTheDocument()

    // Leaving the page takes it off the list of what is on screen.
    page.unmount()
    expect(useFeedStore.getState().shown).toEqual({})
  })

  it('resolves the reposts on a profile', async () => {
    const repost = await somethingWorthReposting(
      app.createAccount({ did: 'did:src', handle: 'src' }),
    )
    mountAs(app.createAccount({ did: 'did:plc:me', handle: 'me.test' }))
    const mine: OwnedChannel = {
      channelID: 'chan1',
      channelKey: KEY,
      name: 'Reposting channel',
      createdAt: '2026-09-01T00:00:00.000Z',
      visibility: 'public',
    }
    useAuthStore.setState({ myDidDht: ME, myChannels: [mine], follows: [] })
    // Where the commit that publishes an owned manifest puts it.
    docStore.set(
      'channel/chan1',
      new TextEncoder().encode(
        sealAsAuthor(
          MY_APP_KEY,
          channelKeyFromBase64(KEY),
          JSON.stringify(manifest(ME, [repost])),
        ),
      ),
    )

    render(
      <>
        <Resolving />
        <HandleDirectory
          handle={ME}
          onItemClick={() => {}}
          onChannelClick={() => {}}
          onHandleClick={() => {}}
          sidebar={<aside />}
          rightSidebar={<aside />}
        />
      </>,
    )

    await waitFor(() =>
      expect(screen.getByText('worth circulating')).toBeInTheDocument(),
    )
    expect(screen.getByText('Reposted by')).toBeInTheDocument()
  })
})
