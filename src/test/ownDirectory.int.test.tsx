// Your own profile page, which is assembled rather than resolved.
//
// Everything a directory carries is something this process already holds — the profile, the
// advertised set and the follows are settings, and each manifest is in the doc. Resolving
// your own did:dht spends a DHT lookup and a Sia download to be told what you wrote, and
// answers with what was last PUBLISHED, so a channel created a minute ago is missing from
// your own profile until the identity loop's next pass.
//
// Somebody ELSE's still resolves, because for them there is no local answer — which is the
// asymmetry this locks, in both directions.

import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)

// The channel round-trip, so a hero card's manifest can be put in the doc cache and NOT
// on the network — which is what tells the two rungs apart.
vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)

// The Curator's read of somebody a page lands on, which records them too (that half is
// pinned in Rust, `a_visit_reads_and_records_and_tells_absent_from_unreachable`).
// The cards' read of each channel is the Curator's too, faked over the same world.
const visitPerson = vi.fn()
vi.mock('../lib/visit', async () => ({
  ...(await import('./fakeModules')).fakeVisitModule(),
  visitPerson: (...args: unknown[]) => visitPerson(...args),
}))

import {
  directory_collection,
  person_tally_collection,
  person_tally_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { HandleDirectory } from '../components/HandleDirectory'
import { channelKeyFromBase64 } from '../core/crypto'
import type { ChannelManifest, ItemRef, OwnedChannel } from '../core/types'
import { useAuthStore } from '../stores/auth'
import { useModerationStore } from '../stores/moderation'
import {
  didOfSync,
  fakeDocStore as docStore,
  sealAsAuthor,
} from './fakeModules'
import {
  appKeyFor,
  createFakeApp,
  mountAs,
  resetAllStores,
} from './setupFakeApp'

/** The AppKey their channel is sealed under. */
const THEIR_APP_KEY = '22'.repeat(32)
/** The signed-in account's, which its own channels are sealed under. */
const MY_APP_KEY = appKeyFor('did:plc:me')

// Real dids, of the keys their channels are sealed under: every channel object is signed
// by its author and checked against the did a reader names, so a label would name somebody
// who signed nothing. Set once the wasm is up, which the int tier's setup does first.
let ME = ''
let THEM = ''
beforeAll(() => {
  ME = didOfSync(MY_APP_KEY)
  THEM = didOfSync(THEIR_APP_KEY)
})
// 32 bytes of base64, the shape a channel key travels in.
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
// A second channel key, so two channels on one profile resolve to two different
// manifests rather than sharing one locator.
const KEY2 = 'ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8='

function manifest(name: string, items: ItemRef[] = []): ChannelManifest {
  return {
    version: 1,
    name,
    description: 'from the doc',
    authorPubkey: 'ed25519:aa',
    authorDidDht: ME,
    publishedAt: '2026-08-27T12:00:00.000Z',
    visibility: 'public',
    items,
  } as ChannelManifest
}

/** A post, identified the way the rest of the system identifies one. */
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

/** Put an owned channel's manifest where the commit that publishes one puts it. */
async function inTheDoc(
  channelID: string,
  name: string,
  items: ItemRef[] = [],
  key = KEY,
) {
  const sealed = sealAsAuthor(
    MY_APP_KEY,
    channelKeyFromBase64(key),
    JSON.stringify(manifest(name, items)),
  )
  docStore.set(`channel/${channelID}`, new TextEncoder().encode(sealed))
}

/** Put a channel's manifest where the pull loop caches a SUBSCRIBED one. Sealed under K
 *  for real, so the read under test decodes it exactly as it decodes a cached resolve. */
async function inTheCache(
  channelID: string,
  name: string,
  items: ItemRef[] = [],
  key = KEY,
) {
  const sealed = sealAsAuthor(
    THEIR_APP_KEY,
    channelKeyFromBase64(key),
    JSON.stringify(manifest(name, items)),
  )
  docStore.set(`sub/${channelID}`, new TextEncoder().encode(sealed))
}

function owned(over: Partial<OwnedChannel> = {}): OwnedChannel {
  return {
    channelID: 'chan1',
    channelKey: KEY,
    name: 'A channel',
    createdAt: '2026-08-27T11:00:00.000Z',
    visibility: 'public',
    ...over,
  }
}

function signedInWith(myChannels: OwnedChannel[]) {
  mountAs(
    createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
  )
  useAuthStore.setState({
    myDidDht: ME,
    myChannels,
    follows: [],
    profile: {
      $type: 'dev.sia.pin.profile',
      username: 'me',
      displayName: 'Me',
      updatedAt: '2026-08-27T10:00:00.000Z',
    },
  })
}

/** A directory record the crawl has read. */
function hold(
  didDht: string,
  displayName: string,
  channels: {
    channelID: string
    key: string
    name: string
    showOnProfile?: boolean
    visibility?: 'private'
  }[] = [],
) {
  docStore.set(
    `${directory_collection()}/${didDht}`,
    new TextEncoder().encode(
      JSON.stringify({
        profile: { username: displayName, displayName },
        channels,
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

/** What they currently publish, as the revalidation finds it.
 *
 *  Deliberately missing `handleFollows`: the resolve casts raw JSON from somebody else's
 *  blob, so a field they do not carry arrives undefined. A fixture that filled in every
 *  field would hide exactly that. */
/** A visit that read somebody's directory. */
function read(record: unknown) {
  return { kind: 'read', record }
}

const ABSENT = { kind: 'absent' }

function published(displayName: string) {
  return {
    profile: { username: displayName, displayName },
    channels: [],
    follows: [],
  }
}

/** A held record whose author follows things, which is the corpus a follower scan reads. */
function holdFollowing(
  didDht: string,
  edges: {
    follows?: { didDht: string; channelID: string }[]
    handleFollows?: string[]
  },
) {
  docStore.set(
    `${directory_collection()}/${didDht}`,
    new TextEncoder().encode(
      JSON.stringify({
        profile: { username: didDht, displayName: didDht },
        channels: [],
        reach: [],
        follows: edges.follows ?? [],
        handleFollows: edges.handleFollows ?? [],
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

function directory(handle: string, onCreate?: () => void) {
  return (
    <HandleDirectory
      handle={handle}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onCreate={onCreate}
      sidebar={<aside />}
      rightSidebar={<aside />}
    />
  )
}

describe('integration: your own directory comes from local state', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    visitPerson.mockReset()
    visitPerson.mockResolvedValue(ABSENT)
  })

  it('renders your channels without resolving anything', async () => {
    signedInWith([owned()])
    await inTheDoc('chan1', 'A channel')

    render(directory(ME))

    await waitFor(() => {
      expect(screen.getByText('A channel')).toBeInTheDocument()
    })
    // The description proves it came out of the MANIFEST rather than off the settings
    // entry, which carries a name and nothing else.
    expect(screen.getByText('from the doc')).toBeInTheDocument()
    expect(visitPerson).not.toHaveBeenCalled()
  })

  it('copies your own profile’s link from its ⋯', async () => {
    signedInWith([owned()])
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    })
    render(directory(ME))
    await userEvent.click(await screen.findByRole('button', { name: 'More' }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }))
    expect(writeText).toHaveBeenCalledWith(`pin://${ME}`)
  })

  it('copies somebody else’s profile link from its ⋯', async () => {
    signedInWith([])
    hold(THEM, 'Them', [])
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    })
    render(directory(THEM))
    await userEvent.click(await screen.findByRole('button', { name: 'More' }))
    expect(
      screen.getByRole('menuitem', { name: /^Block @/ }),
    ).toBeInTheDocument()
    await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }))
    expect(writeText).toHaveBeenCalledWith(`pin://${THEM}`)
  })

  it('follows a profile change that lands while the page is open', async () => {
    // A profile's images land when their upload finishes, after the save has returned and
    // the page is back on screen; the settings read is what brings them, so the page has
    // to follow it rather than keep what it read on opening.
    signedInWith([])
    render(directory(ME))
    await waitFor(() => expect(screen.getByText('Me')).toBeInTheDocument())

    useAuthStore.setState({
      profile: {
        $type: 'dev.sia.pin.profile',
        username: 'me',
        displayName: 'Renamed',
        updatedAt: '2026-08-27T10:05:00.000Z',
      },
    })

    await waitFor(() => expect(screen.getByText('Renamed')).toBeInTheDocument())
  })

  it('follows a channel created while the page is open', async () => {
    signedInWith([])
    render(directory(ME))
    await waitFor(() => expect(screen.getByText('Me')).toBeInTheDocument())

    await inTheDoc('chan1', 'A channel')
    useAuthStore.setState({ myChannels: [owned()] })

    await waitFor(() =>
      expect(screen.getByText('A channel')).toBeInTheDocument(),
    )
  })

  it('shows only what the directory would advertise', async () => {
    // The published set and the local one have to agree, or your own profile tells you
    // something about your reach that isn't true. Unlisted is the half that matters most:
    // it is absent from the directory by construction, and a page that listed it would be
    // the only place claiming otherwise.
    signedInWith([
      owned(),
      owned({ channelID: 'chan3', name: 'Unlisted', visibility: 'secret' }),
      owned({ channelID: 'chan4', name: 'Older', visibility: undefined }),
    ])
    await inTheDoc('chan1', 'A channel')
    await inTheDoc('chan3', 'Unlisted')
    await inTheDoc('chan4', 'Older')

    render(directory(ME))

    await waitFor(() => {
      expect(screen.getByText('A channel')).toBeInTheDocument()
    })
    expect(screen.queryByText('Unlisted')).toBeNull()
    // Visibility absent means UNKNOWN, and unknown is never advertised — the rule that
    // stops a channel written before the field existed being enumerated on a guess.
    expect(screen.queryByText('Older')).toBeNull()
  })

  it('leaves your own channels out of your Following', async () => {
    // An author follows their own channel so it counts toward the CHANNEL. That claim is
    // about the voice; reading it as attention would show a profile following N people
    // while it follows nobody but itself. One follow of somebody else, one of your own —
    // the count is 1 and the list names only theirs.
    signedInWith([owned()])
    useAuthStore.setState({
      follows: [
        { didDht: ME, channelID: 'chan1' },
        { didDht: THEM, channelID: 'ch-theirs' },
      ],
    })
    hold(THEM, 'them', [
      { channelID: 'ch-theirs', key: KEY, name: 'Their voice' },
    ])
    await inTheDoc('chan1', 'A channel')

    render(directory(ME))

    const followingHeading = await screen.findByRole('heading', {
      name: 'Following',
    })
    const section = within(followingHeading.parentElement as HTMLElement)
    await waitFor(() => {
      expect(section.getByText('Their voice')).toBeInTheDocument()
    })
    expect(stat('Following')).toBe('1')
    expect(section.getAllByRole('button')).toHaveLength(1)
  })

  it('names a channel you follow from its author’s directory', async () => {
    // A follow carries no name: the name is the channel's own, and a public channel's
    // author advertises it in their directory, which the crawl holds.
    signedInWith([])
    useAuthStore.setState({
      follows: [{ didDht: THEM, channelID: 'ch-theirs' }],
    })
    hold(THEM, 'them', [
      { channelID: 'ch-theirs', key: KEY, name: 'Their voice' },
    ])

    render(directory(ME))

    await waitFor(() => {
      expect(screen.getByText('Their voice')).toBeInTheDocument()
    })
  })

  it('names a channel somebody else follows from its author’s directory', async () => {
    // Their published follow edge names no channel, so the name comes from what this
    // device holds about the channel's author.
    signedInWith([])
    const AUTHOR = 'did:dht:author'
    holdFollowing(THEM, {
      follows: [{ didDht: AUTHOR, channelID: 'a-pub' }],
    })
    hold(AUTHOR, 'author', [{ channelID: 'a-pub', key: KEY, name: 'A-pub' }])

    render(directory(THEM))

    await waitFor(() => {
      expect(screen.getByText('A-pub')).toBeInTheDocument()
    })
  })

  it('counts YOUR OWN follow toward their followers, beside the held ones', async () => {
    // The corpus is the held `directory/<did>` records and there is never one for you —
    // both crawlers skip your own did on purpose. So without your local edges unioned in,
    // every count you read is short by exactly yourself, on every subject you follow.
    //
    // Two followers, one from each half: a held record that names them, and you. A
    // sabotage of either half reads 1 rather than 2.
    signedInWith([])
    useAuthStore.setState({ handleFollows: [THEM] })
    hold(THEM, 'them')
    holdFollowing('did:dht:someone', { handleFollows: [THEM] })

    render(directory(THEM))

    await waitFor(() => {
      expect(stat('Followers')).toBe('2')
    })
  })

  it('does not credit a person with the followers of their channels', async () => {
    // One to one: somebody who followed one channel followed the channel, and counts on
    // its page rather than on its author's.
    signedInWith([])
    hold(THEM, 'them')
    holdFollowing('did:dht:someone', {
      follows: [{ didDht: THEM, channelID: 'their-techno' }],
    })

    render(directory(THEM))

    await waitFor(() => {
      expect(stat('Followers')).toBe('0')
    })
  })

  it('lists who follows them, and the count is that list', async () => {
    // A wholesale follower is listed; a follower of one channel is not.
    signedInWith([owned()])
    await inTheDoc('chan1', 'A channel')
    holdFollowing('did:dht:fan-of-one', {
      follows: [{ didDht: ME, channelID: 'chan1' }],
    })
    holdFollowing('did:dht:fan-of-all', { handleFollows: [ME] })

    render(directory(ME))

    const followersHeading = await screen.findByRole('heading', {
      name: 'Followers',
    })
    const section = within(followersHeading.parentElement as HTMLElement)
    expect(section.getAllByRole('button')).toHaveLength(1)
    expect(stat('Followers')).toBe('1')
  })

  it('leaves somebody you blocked out of your followers, the list and the number', async () => {
    // Their follow stays in their own directory, which the crawl still reads. A block
    // takes them out of what you publish, so the count you see must not put them back.
    signedInWith([owned()])
    await inTheDoc('chan1', 'A channel')
    holdFollowing('did:dht:fan', { handleFollows: [ME] })
    holdFollowing('did:dht:blocked', { handleFollows: [ME] })
    useModerationStore.setState({
      moderation: {
        blocked: { 'did:dht:blocked': { at: '2026-11-19T00:00:00.000Z' } },
        mutedPeople: [],
        mutedChannels: [],
      } as never,
    })

    render(directory(ME))

    const followersHeading = await screen.findByRole('heading', {
      name: 'Followers',
    })
    const section = within(followersHeading.parentElement as HTMLElement)
    await waitFor(() => expect(stat('Followers')).toBe('1'))
    expect(section.getAllByRole('button')).toHaveLength(1)
  })

  it("shows a person's published follow tally, and says the list is what you know of", async () => {
    // They hold follows from people this device has never read, which arrived by knock;
    // the list is the one wholesale follower the crawl did read.
    signedInWith([])
    holdFollowing('did:dht:fan', { handleFollows: [THEM] })
    docStore.set(
      `${directory_collection()}/${THEM}`,
      new TextEncoder().encode(
        JSON.stringify({
          profile: { username: 'them', displayName: 'them' },
          channels: [],
          reach: [],
          follows: [],
          handleFollows: [],
          followers: {
            kinds: { follow: { count: 7, sampleActors: ['did:dht:fan'] } },
            updatedAt: '2026-09-28T00:00:00.000Z',
          },
          url: 'sia://held',
          epoch: 1,
          seenAt: '2026-09-01T12:00:00.000Z',
        }),
      ),
    )

    render(directory(THEM))

    await waitFor(() => expect(stat('Followers')).toBe('7'))
    expect(screen.getByText('The 1 you know of')).toBeInTheDocument()
  })

  it('shows your own person tally as the engagement loop folded it', async () => {
    signedInWith([])
    docStore.set(
      `${person_tally_collection()}/${person_tally_rkey()}`,
      new TextEncoder().encode(
        JSON.stringify({
          kinds: { follow: { count: 3, sampleActors: [] } },
          updatedAt: '2026-09-28T00:00:00.000Z',
        }),
      ),
    )

    render(directory(ME))

    await waitFor(() => expect(stat('Followers')).toBe('3'))
  })

  it('lists and counts each follow as what it is', async () => {
    // Two channels of one person, and that person wholesale: three follows, three rows.
    signedInWith([owned()])
    useAuthStore.setState({
      follows: [
        { didDht: THEM, channelID: 'ch-techno' },
        { didDht: THEM, channelID: 'ch-cats' },
      ],
      handleFollows: [THEM],
    })
    hold(THEM, 'them', [
      { channelID: 'ch-techno', key: KEY, name: 'Techno' },
      { channelID: 'ch-cats', key: KEY2, name: 'Cats' },
    ])
    await inTheDoc('chan1', 'A channel')

    render(directory(ME))

    await waitFor(() => {
      expect(screen.getByText('Techno')).toBeInTheDocument()
    })
    expect(screen.getByText('Cats')).toBeInTheDocument()
    expect(stat('Following')).toBe('3')
  })

  it('renders a held profile before the network has answered', async () => {
    // The landing costs a doc read rather than a DHT lookup and a Sia download, which is
    // the whole of what the crawl's index buys a page. Holding the resolve open is what
    // makes the assertion about ORDER rather than about the eventual answer.
    signedInWith([owned()])
    hold(THEM, 'from-the-index')
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('from-the-index')).toBeInTheDocument(),
    )
    answer(read(published('from-the-network')))
  })

  it('goes out and looks even when the index answered', async () => {
    // What landing MEANS. The index is only ever as fresh as the crawl's last pass, so a
    // rename or a new channel reaches this page only if it asks.
    signedInWith([owned()])
    hold(THEM, 'from-the-index')
    visitPerson.mockResolvedValue(read(published('from-the-network')))

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('from-the-network')).toBeInTheDocument(),
    )
    expect(visitPerson).toHaveBeenCalled()
  })

  it('keeps a rendered page when the revalidation cannot answer', async () => {
    // A resolve that failed says nothing about whether this identity exists. Replacing a
    // page that rendered with "that identity doesn't resolve" is an inability to read
    // converted into a decision — the shape this codebase has paid for three times.
    signedInWith([owned()])
    hold(THEM, 'from-the-index')
    visitPerson.mockResolvedValue(ABSENT)

    render(directory(THEM))

    await waitFor(() => expect(visitPerson).toHaveBeenCalled())
    expect(screen.getByText('from-the-index')).toBeInTheDocument()
    expect(screen.queryByText(/doesn't resolve/)).toBeNull()
  })

  it('keeps a rendered page when the revalidation reaches nobody', async () => {
    // The same rule when nobody answered at all, which rejects rather than resolving to
    // null: a page the index rendered is not replaced by an error.
    signedInWith([owned()])
    hold(THEM, 'from-the-index')
    visitPerson.mockResolvedValue({
      kind: 'unreachable',
      reason: 'nobody answered',
    })

    render(directory(THEM))

    await waitFor(() => expect(visitPerson).toHaveBeenCalled())
    expect(screen.getByText('from-the-index')).toBeInTheDocument()
    expect(screen.queryByText(/Failed to load/)).toBeNull()
  })

  it('reports an identity it could reach on neither rung as not found', async () => {
    // The other direction, and the reason the one above is a guard rather than a blanket
    // refusal to ever say not-found: with nothing rendered there is no page to protect.
    signedInWith([owned()])
    visitPerson.mockResolvedValue(ABSENT)

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText(/doesn't resolve/)).toBeInTheDocument(),
    )
  })

  it('counts people and channels as one Following', async () => {
    // Following a person and following one of their channels are one act at two grains,
    // and both are public edges the crawl walks. Split across two numbers a profile would
    // report only half of what somebody follows — which is what it did, since the people
    // half was published from the day it shipped and displayed nowhere.
    signedInWith([owned()])
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [],
        follows: [{ didDht: 'did:dht:x', channelID: 'c1', name: 'A channel' }],
        handleFollows: ['did:dht:y', 'did:dht:z'],
      }),
    )

    render(directory(THEM))

    // One channel plus two people. The number is the claim — "Following" itself
    // appears twice on the page, as the stat's label and the section's heading.
    await waitFor(() => expect(screen.getByText('3')).toBeInTheDocument())
  })

  it('renders a profile whose blob carries no follow fields at all', async () => {
    // The page casts what the Curator answers, so a list field the record lacks is
    // undefined here. Somebody who follows nobody is the ordinary case, and mapping over undefined would
    // take the whole page down rather than showing a person with no follows.
    signedInWith([owned()])
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() => expect(screen.getByText('Them')).toBeInTheDocument())
    // The page stands rather than failing to render. The stat's label is unambiguous
    // here precisely BECAUSE they follow nobody: with no follows there is no Following
    // section to share the word with.
    expect(screen.getByText('Following')).toBeInTheDocument()
  })

  it('offers Create on your own profile with no channels to put beside it', async () => {
    // Create moved INTO the channel strip when the strip shrank, so it now renders on a
    // condition it did not used to share with anything. An author with no channels yet is
    // exactly who that affordance is for, and it is the case the move could drop.
    signedInWith([])

    render(directory(ME, () => {}))

    await waitFor(() => expect(screen.getByText('Create')).toBeInTheDocument())
  })

  it('offers nobody else a Create', async () => {
    // The other half. The strip renders for a stranger only when they have channels, so a
    // profile with neither is a header and nothing under it.
    signedInWith([owned()])
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() => expect(screen.getByText('Them')).toBeInTheDocument())
    expect(screen.queryByText('Create')).toBeNull()
  })

  it('still resolves somebody else', async () => {
    signedInWith([owned()])
    await inTheDoc('chan1', 'A channel')

    render(directory('did:dht:someoneelse'))

    await waitFor(() => {
      expect(visitPerson).toHaveBeenCalled()
    })
    // And it does not quietly show them YOUR channels.
    expect(screen.queryByText('A channel')).toBeNull()
  })
})

describe("integration: somebody else's hero cards walk the resolution ladder", () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    visitPerson.mockReset()
    visitPerson.mockResolvedValue(ABSENT)
  })

  it('resolves a channel it holds nothing cached for', async () => {
    // The other rung, and the reason the one above is a preference rather than the only
    // path: a stranger's channel is in nobody's cache the first time.
    signedInWith([owned()])
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(manifest('Resolved channel')),
    )
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Resolved channel' }],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Resolved channel')).toBeInTheDocument(),
    )
  })

  it('draws a private channel this identity is not in from its profile', async () => {
    // Its posts are sealed for members and its head is not: the card is the page a
    // non-member is shown, with nothing behind it for the feed.
    signedInWith([owned()])
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify({
        ...manifest('The back room'),
        visibility: 'private',
        items: [post('members only', '2026-08-27T12:00:00.000Z')],
      }),
    )
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'The back room' }],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('The back room')).toBeInTheDocument(),
    )
    expect(screen.queryByText('members only')).toBeNull()
  })

  it('draws a card from the index before the directory resolves', async () => {
    // The crawl's record names each channel and carries its K, so a channel this device
    // already holds is a card for the price of a doc read — before any lookup. Holding the
    // resolve open is what makes this about ORDER rather than the eventual answer.
    signedInWith([owned()])
    await inTheCache('theirs', 'From the index')
    hold(THEM, 'them', [
      { channelID: 'theirs', key: KEY, name: 'Their channel' },
    ])
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('From the index')).toBeInTheDocument(),
    )
    answer(null)
  })

  it('names a channel the index lists but this device does not hold, then fills it in', async () => {
    // The record carries K and the name but not the manifest. The card appears with the
    // name at once, beside the ones held, and fills in from the read that is happening
    // anyway rather than resolving here.
    signedInWith([owned()])
    hold(THEM, 'them', [
      { channelID: 'theirs', key: KEY, name: 'Their channel' },
    ])
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(manifest('Only from the network')),
    )
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Their channel')).toBeInTheDocument(),
    )
    expect(screen.queryByText('Only from the network')).toBeNull()

    answer(
      read({
        profile: { username: 'them', displayName: 'them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Their channel' }],
        follows: [],
      }),
    )
    await waitFor(() =>
      expect(screen.getByText('Only from the network')).toBeInTheDocument(),
    )
  })

  it('shows a private channel it cannot read in the same step as the public one it holds', async () => {
    // A private channel this identity is not in has no held manifest, only a head the
    // network read returns — so it used to appear a step after the public cards.
    signedInWith([owned()])
    await inTheCache('theirs', 'Held public')
    hold(THEM, 'them', [
      { channelID: 'theirs', key: KEY, name: 'Held public' },
      {
        channelID: 'backroom',
        key: KEY2,
        name: 'The back room',
        visibility: 'private',
      },
    ])
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Held public')).toBeInTheDocument(),
    )
    expect(screen.getByText('The back room')).toBeInTheDocument()
    expect(screen.getByText('Private')).toBeInTheDocument()
    answer(null)
  })

  it('drops a named card when the read finds nothing published', async () => {
    signedInWith([owned()])
    hold(THEM, 'them', [
      { channelID: 'theirs', key: KEY, name: 'Never published' },
    ])
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Never published')).toBeInTheDocument(),
    )
    answer(
      read({
        profile: { username: 'them', displayName: 'them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Never published' }],
        follows: [],
      }),
    )
    await waitFor(() =>
      expect(screen.queryByText('Never published')).toBeNull(),
    )
    expect(screen.getByText('them')).toBeInTheDocument()
  })

  it('re-reads a channel it drew from the cache', async () => {
    // What landing means, for a card. `sub/` is only as fresh as the pull loop that fills
    // it, and landing on a page is going to look.
    signedInWith([owned()])
    await inTheCache('theirs', 'Stale name')
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(manifest('Current name')),
    )
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Their channel' }],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Current name')).toBeInTheDocument(),
    )
    expect(screen.queryByText('Stale name')).toBeNull()
  })

  it('draws a cached card and keeps it when the re-read cannot answer', async () => {
    // Both halves of the rung the page used to skip. A channel you subscribe to is already
    // in the doc, so the card costs a doc read where it used to cost a DHT lookup and a
    // Sia download for the same bytes — and nothing publishes the locator here, so the
    // network CANNOT answer and the card on screen can be the cache's and nothing else.
    //
    // Then it stays. The network saying nothing is not the author saying the channel is
    // gone; dropping the card on a failed re-read would be an inability to read converted
    // into a decision.
    signedInWith([owned()])
    await inTheCache('theirs', 'From the cache')
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Their channel' }],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('From the cache')).toBeInTheDocument(),
    )
    // From the MANIFEST rather than the directory's name field, which carries a name and
    // nothing else — so this could not have come from the channel list alone.
    expect(screen.getByText('from the doc')).toBeInTheDocument()
    // Held PAST the re-read rather than only up to it.
    await waitFor(() => expect(visitPerson).toHaveBeenCalled())
    expect(screen.getByText('From the cache')).toBeInTheDocument()
  })

  it('does not write a browsed channel into the subscribed cache', async () => {
    // `sub/` has one writer. The pull loop sweeps it down to the subscription set every
    // pass, so a stranger's manifest recorded here is deleted on the next one — the write
    // and the delete each re-mirroring the whole doc to Sia, to cache nothing.
    signedInWith([owned()])
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(manifest('Resolved channel')),
    )
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [{ channelID: 'theirs', key: KEY, name: 'Resolved channel' }],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('Resolved channel')).toBeInTheDocument(),
    )
    expect(docStore.has('sub/theirs')).toBe(false)
  })
})

describe('integration: a profile is a feed of what its channels published', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    visitPerson.mockReset()
    visitPerson.mockResolvedValue(ABSENT)
  })

  it('merges your own included channels into one list', async () => {
    // One person, one feed. Which of their voices a post came from is a line on the row,
    // not a heading it sits under — a page that stacked a list per channel would still be
    // a directory rather than a profile.
    signedInWith([
      owned(),
      owned({ channelID: 'chan2', channelKey: KEY2, name: 'Second' }),
    ])
    await inTheDoc('chan1', 'A channel', [
      post('from the first', '2026-09-01T00:00:00.000Z'),
    ])
    await inTheDoc(
      'chan2',
      'Second',
      [post('from the second', '2026-09-02T00:00:00.000Z')],
      KEY2,
    )

    render(directory(ME))

    await waitFor(() =>
      expect(screen.getByText('from the first')).toBeInTheDocument(),
    )
    expect(screen.getByText('from the second')).toBeInTheDocument()
  })

  it('leaves out a channel you kept off your profile', async () => {
    // The flag's whole point, on the source that owns it: settings. The channel stays
    // advertised — findable and followable — and only its posts stop standing for you,
    // which is what makes this separate from `advertised`.
    signedInWith([
      owned(),
      owned({
        channelID: 'chan2',
        channelKey: KEY2,
        name: 'Kept off',
        showOnProfile: false,
      }),
    ])
    await inTheDoc('chan1', 'A channel', [
      post('on the profile', '2026-09-01T00:00:00.000Z'),
    ])
    await inTheDoc(
      'chan2',
      'Kept off',
      [post('off the profile', '2026-09-02T00:00:00.000Z')],
      KEY2,
    )

    render(directory(ME))

    await waitFor(() =>
      expect(screen.getByText('on the profile')).toBeInTheDocument(),
    )
    expect(screen.queryByText('off the profile')).toBeNull()
    // The channel itself is still listed — this is a feed decision, not a reach one.
    expect(screen.getByText('Kept off')).toBeInTheDocument()
  })

  it("honours somebody else's flag, which travels in their directory", async () => {
    // The published half. The author decides what stands for them, and a reader's page
    // has to read that decision off the blob rather than deciding for itself.
    signedInWith([owned()])
    const { publishInWorld } = await import('./fakeModules')
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify(
        manifest('Shown', [post('theirs, shown', '2026-09-01T00:00:00.000Z')]),
      ),
    )
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY2),
      JSON.stringify(
        manifest('Hidden', [
          post('theirs, hidden', '2026-09-02T00:00:00.000Z'),
        ]),
      ),
    )
    visitPerson.mockResolvedValue(
      read({
        profile: { username: 'them', displayName: 'Them' },
        channels: [
          { channelID: 'shown', key: KEY, name: 'Shown' },
          {
            channelID: 'hidden',
            key: KEY2,
            name: 'Hidden',
            showOnProfile: false,
          },
        ],
        follows: [],
      }),
    )

    render(directory(THEM))

    await waitFor(() =>
      expect(screen.getByText('theirs, shown')).toBeInTheDocument(),
    )
    expect(screen.queryByText('theirs, hidden')).toBeNull()
  })

  it('carries the flag on a card drawn from the crawl index', async () => {
    // The third source. A record the crawl holds names each channel and carries the flag
    // beside its K, so the page has to read it there too — rendering from the index and
    // deciding inclusion only after the resolve would show a post the author kept off
    // their profile for as long as the lookup takes.
    signedInWith([owned()])
    await inTheCache('hidden', 'Hidden', [
      post('held but kept off', '2026-09-02T00:00:00.000Z'),
    ])
    hold(THEM, 'them', [
      { channelID: 'hidden', key: KEY, name: 'Hidden', showOnProfile: false },
    ])
    let answer: (visit: unknown) => void = () => {}
    visitPerson.mockReturnValue(
      new Promise((resolve) => {
        answer = resolve
      }),
    )

    render(directory(THEM))

    await waitFor(() => expect(screen.getByText('them')).toBeInTheDocument())
    // The card is there — the channel is advertised — and its posts are not.
    expect(screen.getByText('Hidden')).toBeInTheDocument()
    expect(screen.queryByText('held but kept off')).toBeNull()
    answer(null)
  })
})
