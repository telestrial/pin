// A channel you do not hold, opened to look at.
//
// Until now, arriving at a channel page meant you had already watched it — which is why
// the page only ever offered to un-watch. The crawl changed that: a search hit names a
// public channel and carries its K, and so does a card on somebody's profile, so you can
// land on a channel with no relationship to it at all.
//
// The key is what makes that readable, and it travels on the navigation rather than in any
// store: nothing persists a channel you are merely looking at. So these cover the rung the
// page grew — resolve with the key in hand — and the negative that says the key is doing
// the work.

import {
  act,
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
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

import userEvent from '@testing-library/user-event'
import {
  directory_collection,
  endorse_collection,
  engagement_subject,
  fold_channel_follows,
  follow_rkey,
  tally_collection,
  tally_rkey,
  thread_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ChannelView } from '../components/channel/ChannelView'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import type { ChannelManifest, ItemRef } from '../core/types'
import { ensureWasm } from '../core/wasm'
import { command } from '../lib/api'
import { readConversation } from '../lib/channelConversations'
import { startWatching } from '../lib/watch'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useVisitedStore } from '../stores/visited'
import {
  didOfSync,
  fakeDocStore as docStore,
  publishFakeConversations,
  publishFakeTallies,
} from './fakeModules'
import {
  createFakeApp,
  mountAs,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

/** The AppKey their channel is sealed under. */
const THEIR_APP_KEY = '22'.repeat(32)

// Their real did, which their channel's manifest is signed by and the page checks it against.
// Set once the wasm is up, which the int tier's setup does first.
let THEM = ''
beforeAll(() => {
  THEM = didOfSync(THEIR_APP_KEY)
})
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'theirchannel0001'

function post(body: string, publishedAt: string): ItemRef {
  return {
    id: `id-${body}`,
    itemURL: `sia://${body}`,
    type: 'text',
    title: '',
    summary: body,
    publishedAt,
    mimeType: 'text/markdown',
    byteSize: 32,
  } as ItemRef
}

function manifest(
  name: string,
  items: ItemRef[],
  visibility = 'public',
): ChannelManifest {
  return {
    version: 1,
    name,
    description: 'theirs',
    authorPubkey: 'ed25519:aa',
    authorDidDht: THEM,
    publishedAt: '2026-09-01T00:00:00.000Z',
    visibility,
    items,
  } as ChannelManifest
}

/** What their channel currently publishes, behind the locator K derives. */
async function published(items: ItemRef[], visibility = 'public') {
  const { publishInWorld } = await import('./fakeModules')
  publishInWorld(
    THEIR_APP_KEY,
    channelKeyFromBase64(KEY),
    JSON.stringify(manifest('Their channel', items, visibility)),
  )
}

/** A held directory record whose author follows this channel — the corpus a follower
 *  scan reads, and the only place a follower can be learned from. */
function holdFollower(didDht: string) {
  docStore.set(
    `${directory_collection()}/${didDht}`,
    new TextEncoder().encode(
      JSON.stringify({
        profile: { username: didDht, displayName: didDht },
        channels: [],
        reach: [],
        follows: [{ didDht: THEM, channelID: CHANNEL }],
        handleFollows: [],
        url: 'sia://held',
        epoch: 1,
        seenAt: '2026-09-01T12:00:00.000Z',
      }),
    ),
  )
}

/** The number a `Stat` is showing, by the label under it.
 *
 *  Found by SHAPE — a number (or the uncounted dash) directly above the label — because
 *  the same word is also a section heading further down the page. */
function stat(label: string): string {
  for (const el of screen.getAllByText(label)) {
    const n = el.previousElementSibling?.textContent ?? ''
    if (/^(\d+|—)$/.test(n)) return n
  }
  return ''
}

function view(channelKey?: string, channelID = CHANNEL) {
  return render(
    <ChannelView
      authorHandle=""
      channelID={channelID}
      channelKey={channelKey}
      authorDid={THEM}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
}

describe('integration: browsing a channel you do not hold', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('reads it with the key the navigation carried', async () => {
    await published([post('something they wrote', '2026-09-02T00:00:00.000Z')])

    view(KEY)

    await waitFor(() =>
      expect(screen.getByText('something they wrote')).toBeInTheDocument(),
    )
    // The description comes from the MANIFEST and from nowhere else — no settings entry,
    // no directory row carries one — so it could only have come from the resolve. Nothing
    // local knows this channel at all.
    expect(screen.getByText('theirs')).toBeInTheDocument()
  })

  it('reads nothing without one', async () => {
    // The negative that makes the above mean something: the same page, the same published
    // channel, and no key. K both locates and decrypts, so without it there is not even a
    // locator to resolve — which is the property that keeps an unlisted channel unlisted,
    // seen from the reader's side.
    await published([post('something they wrote', '2026-09-02T00:00:00.000Z')])

    view(undefined)

    await new Promise((r) => setTimeout(r, 20))
    expect(screen.queryByText('something they wrote')).toBeNull()
  })

  it('counts the channel followers it holds, and you among them', async () => {
    // Two followers from the two halves the corpus has: a held record that names the
    // channel, and your own local edge, which is never in the index because the crawl
    // does not read you.
    await published([post('a post', '2026-09-02T00:00:00.000Z')])
    holdFollower('did:dht:someone')
    useAuthStore.setState({
      myDidDht: 'did:dht:me',
      follows: [{ didDht: THEM, channelID: CHANNEL }],
    })

    view(KEY)

    await waitFor(() => expect(stat('Followers')).toBe('2'))
  })

  it('does not count the wholesale followers of its author', async () => {
    // One to one: following a person is following the person, and counts on their profile.
    // A channel's number is the people who followed the channel.
    await published([post('a post', '2026-09-02T00:00:00.000Z')])
    docStore.set(
      `${directory_collection()}/did:dht:fan`,
      new TextEncoder().encode(
        JSON.stringify({
          profile: { username: 'fan', displayName: 'fan' },
          channels: [],
          reach: [],
          follows: [],
          handleFollows: [THEM],
          url: 'sia://held',
          epoch: 1,
          seenAt: '2026-09-01T12:00:00.000Z',
        }),
      ),
    )

    view(KEY)

    await waitFor(() => expect(stat('Followers')).toBe('0'))
  })

  it("shows the author's published count, and says the list is what you know of", async () => {
    // The author holds follows from people this device has never read — they arrived by
    // knock — so the number is their tally and the list is the part of it visible here.
    await published([post('a post', '2026-09-02T00:00:00.000Z')])
    holdFollower('did:dht:direct')
    docStore.set(
      `${tally_collection()}/${tally_rkey(CHANNEL, CHANNEL)}`,
      new TextEncoder().encode(
        JSON.stringify({
          kinds: {
            follow: { count: 5, setRoot: 'root', sampleActors: [THEM] },
          },
          updatedAt: '2026-09-28T00:00:00.000Z',
        }),
      ),
    )

    view(KEY)

    await waitFor(() => expect(stat('Followers')).toBe('5'))
    await userEvent.click(screen.getByRole('button', { name: /Followers/ }))
    const list = within(screen.getByRole('region', { name: 'Followers' }))
    expect(list.getByText('The 1 you know of')).toBeInTheDocument()
  })

  it('recounts when the crawl records a follower after the page opened', async () => {
    // Following somebody reads them a moment AFTER the press, so a count taken at the
    // press has only what was held then. The record landing is what has to move it.
    await published([post('a post', '2026-09-02T00:00:00.000Z')])
    holdFollower('did:dht:first')

    view(KEY)
    await waitFor(() => expect(stat('Followers')).toBe('1'))

    const { putRecord } = await import('../lib/docs')
    await act(() =>
      putRecord(
        directory_collection(),
        'did:dht:later',
        new TextEncoder().encode(
          JSON.stringify({
            profile: null,
            channels: [],
            reach: [],
            follows: [{ didDht: THEM, channelID: CHANNEL }],
            handleFollows: [],
            url: 'sia://held',
            epoch: 1,
            seenAt: '2026-09-01T12:00:00.000Z',
          }),
        ),
      ),
    )
    await waitFor(() => expect(stat('Followers')).toBe('2'))
  })

  it('opens the list behind the number', async () => {
    // Folded away until asked for, because the page body is the channel's feed. The
    // channel's own followers only — somebody following its author is not among them.
    await published([post('a post', '2026-09-02T00:00:00.000Z')])
    holdFollower('did:dht:direct')
    docStore.set(
      `${directory_collection()}/did:dht:fan`,
      new TextEncoder().encode(
        JSON.stringify({
          profile: { username: 'fan', displayName: 'fan' },
          channels: [],
          reach: [],
          follows: [],
          handleFollows: [THEM],
          url: 'sia://held',
          epoch: 1,
          seenAt: '2026-09-01T12:00:00.000Z',
        }),
      ),
    )

    view(KEY)

    await waitFor(() => expect(stat('Followers')).toBe('1'))
    expect(screen.queryByRole('region', { name: 'Followers' })).toBeNull()

    await userEvent.click(screen.getByRole('button', { name: /Followers/ }))

    const list = within(screen.getByRole('region', { name: 'Followers' }))
    expect(list.getAllByRole('button')).toHaveLength(1)
  })

  it('shows a non-member of a secret channel only that they are not invited', async () => {
    // Sealed as the publish path seals it, so the key finds the channel and reads nothing:
    // no posts, no count, and no relation to offer — there is nothing to watch or follow
    // through without an invitation.
    await published([post('a post', '2026-09-02T00:00:00.000Z')], 'secret')
    holdFollower('did:dht:someone')

    view(KEY)

    expect(await screen.findByText('You’re not invited.')).toBeInTheDocument()
    expect(screen.queryByText('a post')).toBeNull()
    expect(screen.queryByText('Followers')).toBeNull()
    expect(screen.queryByText('Watch')).toBeNull()
    expect(screen.queryByText('Follow')).toBeNull()
  })

  it('shows a non-member of a private channel its page and not its posts', async () => {
    // The profile rides in the manifest's head, readable with the key; the posts are sealed
    // for members. So the page names the channel and says who may read it, and the one
    // relation it offers is asking to be let in.
    await published(
      [post('a members post', '2026-09-02T00:00:00.000Z')],
      'private',
    )

    view(KEY)

    expect(
      await screen.findByText('Only approved members can read this channel.'),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('heading', { name: 'Their channel' }),
    ).toBeInTheDocument()
    expect(screen.getByText('theirs')).toBeInTheDocument()
    expect(screen.getByText('Private')).toBeInTheDocument()
    expect(screen.queryByText('a members post')).toBeNull()
    expect(screen.queryByText('You’re not invited.')).toBeNull()
    // Asking to be let in, and not watching: there is nothing to watch without leave.
    expect(screen.getByRole('button', { name: 'Follow' })).toBeInTheDocument()
    expect(screen.queryByText('Watch')).toBeNull()
  })

  it('shows a non-member of a private channel how many follow it, and not who', async () => {
    // The count rides in the head of its tallies, readable with the key; who those
    // followers are is its members, sealed for members. So a number, and nothing to open.
    await published(
      [post('a members post', '2026-09-02T00:00:00.000Z')],
      'private',
    )
    publishFakeTallies(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      {
        [CHANNEL]: {
          kinds: {
            follow: { count: 3, setRoot: 'root', sampleActors: [THEM] },
          },
          updatedAt: '2026-10-05T00:00:00.000Z',
        },
      },
      3,
    )

    view(KEY)

    await waitFor(() => expect(stat('Followers')).toBe('3'))
    expect(screen.queryByRole('button', { name: /Followers/ })).toBeNull()
  })

  it('leaves a channel you watch to the feed store', async () => {
    // The rung above. A watched channel is kept current by the pull loop and is already in
    // the store, so the page must not go resolving one — the ladder is preference-ordered,
    // and spending a DHT lookup and a Sia download for bytes already in hand is the thing
    // it exists to stop.
    useAuthStore.setState({
      subscriptions: [
        {
          authorHandle: '',
          authorDID: '',
          didDht: THEM,
          channelID: CHANNEL,
          channelKey: KEY,
          addedAt: '2026-09-01T00:00:00.000Z',
        },
      ],
    })
    useFeedStore.setState({
      manifests: {
        [CHANNEL]: manifest('From the store', [
          post('held already', '2026-09-03T00:00:00.000Z'),
        ]),
      },
    })
    // Nothing is published, so a resolve could not answer even if it were attempted.

    view(KEY)

    await waitFor(() =>
      expect(screen.getByText('From the store')).toBeInTheDocument(),
    )
  })
})

describe('integration: who follows a private channel you belong to', () => {
  const MY_APP_KEY = '33'.repeat(32)
  const OTHER_APP_KEY = '44'.repeat(32)
  // The channel K derives, which is what its follows name and what the checks hold them to.
  let ID = ''
  let stop: () => void = () => {}

  beforeEach(async () => {
    ID = await deriveChannelID(channelKeyFromBase64(KEY))
    resetAllStores()
    docStore.clear()
    const me = createFakeApp().createAccount({
      did: 'did:plc:member',
      handle: 'member.test',
    })
    mountAs(me)
    stop = await settingsFromCurator(me)
    await command({ verb: 'watch', author: THEM, channelKey: KEY })
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(1),
    )
    useAuthStore.setState({ myDidDht: didOfSync(MY_APP_KEY) })
    useFeedStore.setState({
      manifests: {
        [ID]: manifest('The back room', [], 'private'),
      },
    })
    // This identity follows it: the record its Curator writes for a member who watches.
    docStore.set(
      `${endorse_collection()}/${follow_rkey(ID)}`,
      new TextEncoder().encode('{}'),
    )
  })
  afterEach(() => {
    stop()
    cleanup()
  })

  /** Their channel's tallies as published, following by these AppKeys, with `head` as the
   *  count non-members are shown. */
  function followedBy(appKeys: string[], head: number) {
    publishFakeTallies(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.parse(
        fold_channel_follows(THEM, ID, appKeys, '2026-10-05T00:00:00.000Z'),
      ),
      head,
    )
  }

  it('lists every follower its author published, and raises nothing when it checks out', async () => {
    followedBy([MY_APP_KEY, OTHER_APP_KEY], 2)

    view(KEY, ID)

    await waitFor(() => expect(stat('Followers')).toBe('2'))
    await userEvent.click(screen.getByRole('button', { name: /Followers/ }))
    const list = within(screen.getByRole('region', { name: 'Followers' }))
    expect(list.getAllByRole('button')).toHaveLength(2)
    expect(list.queryByText(/you know of/)).toBeNull()
    expect(
      list.queryByText(/not on this list|different count|doesn’t match/),
    ).toBeNull()
  })

  it('reads Following, and asks before leaving', async () => {
    // Watching a private channel you belong to IS following it, and letting go is leaving:
    // the author's next pass takes the seat away. So it asks, and a no changes nothing.
    view(KEY, ID)
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false)

    await userEvent.click(
      await screen.findByRole('button', { name: 'Following' }),
    )
    expect(confirm).toHaveBeenCalledOnce()
    expect(useAuthStore.getState().subscriptions).toHaveLength(1)

    confirm.mockReturnValueOnce(true)
    await userEvent.click(screen.getByRole('button', { name: 'Following' }))
    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toHaveLength(0),
    )
    confirm.mockRestore()
  })

  it('says so when outsiders are shown another count, or you are left off', async () => {
    followedBy([OTHER_APP_KEY], 40)

    view(KEY, ID)

    await waitFor(() => expect(stat('Followers')).toBe('1'))
    await userEvent.click(screen.getByRole('button', { name: /Followers/ }))
    const list = within(screen.getByRole('region', { name: 'Followers' }))
    expect(
      list.getByText(
        'People outside this channel are shown a different count.',
      ),
    ).toBeInTheDocument()
    expect(list.getByText('You’re not on this list yet.')).toBeInTheDocument()
  })
})

describe('integration: the relation you have with a channel', () => {
  let stop: () => void = () => {}
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    const me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me.test',
    })
    mountAs(me)
    stop = await settingsFromCurator(me)
  })
  afterEach(() => {
    stop()
    cleanup()
  })

  it('offers both relations on a public channel you have neither with', async () => {
    // The state that could not exist before: on a channel page, holding nothing. Both are
    // offered because both are available — public and private are a choice here, and the
    // page is where it gets made.
    await published([post('a post of theirs', '2026-09-02T00:00:00.000Z')])

    view(KEY)

    await waitFor(() => expect(screen.getByText('Watch')).toBeInTheDocument())
    expect(screen.getByText('Follow')).toBeInTheDocument()
  })

  it('starts watching from the key in hand, with no second fetch', async () => {
    await published([post('a post of theirs', '2026-09-02T00:00:00.000Z')])
    view(KEY)
    await waitFor(() => screen.getByText('Watch'))

    await userEvent.click(screen.getByText('Watch'))

    // Kept by the key: a watch is filed under the channelID its key derives.
    const id = await deriveChannelID(channelKeyFromBase64(KEY))
    await waitFor(() =>
      expect(
        useAuthStore.getState().subscriptions.map((s) => s.channelID),
      ).toEqual([id]),
    )
    // The page still shows the channel after the toggle. Deliberately NOT a claim about
    // WHERE those bytes came from: the page's own cold-mount refresh would put them there
    // too, a round trip later, so this cannot tell seeding apart from it. What seeding
    // guarantees is covered directly below.
  })

  it('hides Watch once you follow, because following already watches', async () => {
    // Three states, not two toggles. Watching beside Following would name a fourth that
    // does not exist — and a user who unticked it would be asking to follow publicly
    // while not reading, which the mechanism cannot do.
    await published([post('a post of theirs', '2026-09-02T00:00:00.000Z')])
    useAuthStore.setState({
      follows: [{ didDht: THEM, channelID: CHANNEL, name: 'Their channel' }],
    })

    view(KEY)

    await waitFor(() =>
      expect(screen.getByText('Following')).toBeInTheDocument(),
    )
    expect(screen.queryByText('Watch')).toBeNull()
    expect(screen.queryByText('Watching')).toBeNull()
  })
})

describe('starting a watch seeds what the page falls back to', () => {
  let stop: () => void = () => {}
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    const me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me.test',
    })
    mountAs(me)
    stop = await settingsFromCurator(me)
  })
  afterEach(() => stop())

  it('records the channel and its posts from the manifest in hand', async () => {
    // The moment a watch starts, the page reading that channel stops being the browsed
    // one and becomes the store-backed one. If the store has nothing, that page is blank
    // until a refresh lands — for bytes that were already on screen.
    //
    // Tested here rather than through the UI because a rendered page cannot tell this
    // apart from the refresh that follows it: both end with the posts showing, and only
    // one of them does it without a round trip.
    const m = manifest('Their channel', [
      post('already in hand', '2026-09-02T00:00:00.000Z'),
    ])

    await startWatching({
      authorHandle: '',
      didDht: THEM,
      channelID: CHANNEL,
      channelKey: KEY,
      manifest: m,
    })

    const id = await deriveChannelID(channelKeyFromBase64(KEY))
    await waitFor(() =>
      expect(
        useAuthStore.getState().subscriptions.map((x) => x.channelID),
      ).toEqual([id]),
    )
    expect(useFeedStore.getState().manifests[CHANNEL]).toEqual(m)
    expect(useFeedStore.getState().entries.map((e) => e.item.summary)).toEqual([
      'already in hand',
    ])
  })
})

describe('what a looked-at channel shows beside its posts', () => {
  beforeEach(() => {
    resetAllStores()
    useVisitedStore.setState({ channels: {} })
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('comes with the visit and is kept off the doc', async () => {
    // A channel nobody here reads or owns has nothing keeping its engagement in the doc —
    // the pull loop deletes what it finds of one — so the page holds what its visit read:
    // the counts on each row, and the words a post's page shows.
    const channelID = await deriveChannelID(channelKeyFromBase64(KEY))
    const publishedAt = '2026-09-02T00:00:00.000Z'
    await published([post('something they wrote', publishedAt)])
    await ensureWasm()
    const subject = engagement_subject(channelID, publishedAt, undefined)
    publishFakeTallies(THEIR_APP_KEY, channelKeyFromBase64(KEY), {
      [subject]: {
        kinds: { comment: { count: 1, setRoot: 'r', sampleActors: [] } },
        updatedAt: '2026-09-02T01:00:00.000Z',
      },
    })
    publishFakeConversations(THEIR_APP_KEY, channelKeyFromBase64(KEY), {
      [subject]: {
        comments: [
          {
            kind: 'comment',
            actor: 'did:dht:commenter',
            subject,
            version: 'v',
            createdAt: '2026-09-02T00:30:00.000Z',
            sig: 's',
            body: 'what somebody said back',
          },
        ],
        updatedAt: '2026-09-02T01:00:00.000Z',
        withheld: [],
      },
    })

    view(KEY, channelID)

    await waitFor(() =>
      expect(screen.getByTitle('1 comment')).toBeInTheDocument(),
    )
    const conversation = await readConversation('aa'.repeat(32), {
      channelID,
      publishedAt,
    })
    expect(conversation?.comments.map((c) => c.body)).toEqual([
      'what somebody said back',
    ])
    expect(
      [...docStore.keys()].filter(
        (k) =>
          k.startsWith(`${tally_collection()}/`) ||
          k.startsWith(`${thread_collection()}/`),
      ),
    ).toEqual([])
  })
})
