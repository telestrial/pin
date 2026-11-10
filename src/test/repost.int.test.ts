// Reading a portal along the source author's floor rung — the whole chain a repost
// resolves through, with nothing subscribed and nothing cached:
//
//   did:dht -> `_dir` -> their directory -> K -> the channel locator -> the item
//
// The point of driving it end to end is that each of the four outcomes is a DIFFERENT
// place in that chain giving out, and three of them look alike from the outside. A
// reader that couldn't tell them apart would either show a retracted post forever or
// drop a live one over a slow DHT.

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
// Wrapped so a case can count the directory reads a resolver makes.
vi.mock('../lib/visit', async () => {
  const fake = (await import('./fakeModules')).fakeVisitModule()
  return { ...fake, lookUpPerson: vi.fn(fake.lookUpPerson) }
})

import { deletePublishedItem } from '../core/channels'
import { channelKeyFromBase64 } from '../core/crypto'
import { portalKey } from '../core/feed'
import { DIRECTORY_DOC_VERSION } from '../core/identityDoc'
import type { ChannelManifest, ItemRef } from '../core/types'
import {
  commitChannelManifest,
  resolveChannelViaLocator,
} from '../lib/channelLocator'
import { readTally, warmChannelTallies } from '../lib/channelTallies'
import {
  commentRepostTargetFor,
  type HeldChannels,
  isPermanent,
  makePortalResolver,
  targetOf,
} from '../lib/repost'
import { lookUpPerson } from '../lib/visit'
import {
  fakeDocStore as docStore,
  publishFakeDirectory,
  publishFakeTallies,
  unpublishFakeDirectory,
  unpublishFakeLocator,
} from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  FAKE_APP_KEY_HEX,
  type FakeAccount,
  publishTextPost,
  resetAllStores,
} from './setupFakeApp'

// The source author's real did, set as each case makes its author: the portal's did is what
// the source channel's manifest is checked against, so it has to be the did that signed it.
let SOURCE_DID = ''

type Channel = { channelID: string; channelKey: string }

/** What the source author publishes about themselves. `channels` is where K comes from,
 *  and so it is the whole of what makes their content reachable. */
async function advertise(channels: Channel[]) {
  await publishFakeDirectory(SOURCE_DID, {
    version: DIRECTORY_DOC_VERSION,
    profile: null,
    channels: channels.map((c) => ({
      channelID: c.channelID,
      key: c.channelKey,
      name: 'Their channel',
    })),
    follows: [],
    handleFollows: [],
    updatedAt: new Date().toISOString(),
  })
}

/** A source author with one advertised channel holding one post — the arrangement every
 *  case below starts from and then breaks somewhere different. */
async function aChannelWorthReposting(author: FakeAccount) {
  const channel = await authorCreateChannel(author, { name: 'Their channel' })
  const item = await publishTextPost(author, channel, 'worth circulating')
  await advertise([channel])
  return { channel, item }
}

function portal(channelID: string, item: ItemRef) {
  return targetOf({
    didDht: SOURCE_DID,
    channelID,
    publishedAt: item.publishedAt,
    repostedAt: new Date().toISOString(),
  })
}

const COMMENTER = 'did:dht:bob'
const SAID_AT = '2026-08-24T09:00:00.000Z'

/** The same portal, narrowed to one comment on that post. */
function commentPortal(channelID: string, item: ItemRef) {
  return targetOf({
    didDht: SOURCE_DID,
    channelID,
    publishedAt: item.publishedAt,
    repostedAt: new Date().toISOString(),
    comment: { actor: COMMENTER, createdAt: SAID_AT },
  })
}

/** What the HOST publishes on that post — the only place a comment portal reads from. */
function hostPublishes(
  bodies: { actor: string; createdAt: string; body: string }[],
) {
  return async () =>
    bodies.map((b) => ({
      kind: 'comment',
      actor: b.actor,
      subject: 'sub',
      version: 'bafkreiabc',
      createdAt: b.createdAt,
      sig: `sig-${b.createdAt}`,
      body: b.body,
    }))
}

describe('integration: resolving a portal', () => {
  let app: ReturnType<typeof createFakeApp>
  let author: FakeAccount
  let reader: FakeAccount

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    app = createFakeApp()
    author = app.createAccount({ did: 'did:src', handle: 'src' })
    SOURCE_DID = author.didDht
    // A different account holding no subscription and no key: everything the reader
    // learns, it learns from the author's own published directory.
    reader = app.createAccount({ did: 'did:reader', handle: 'reader' })
  })

  it('reads the post through the directory, with nothing subscribed', async () => {
    const { channel, item } = await aChannelWorthReposting(author)

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )

    expect(outcome.state).toBe('resolved')
    if (outcome.state !== 'resolved') return
    expect(outcome.item.summary).toBe('worth circulating')
    expect(outcome.source.name).toBe('Their channel')
    expect(outcome.source.channelKey).toBe(channel.channelKey)
    expect(outcome.source.authorDidDht).toBe(SOURCE_DID)
  })

  it('reads a comment through the host that publishes it', async () => {
    // Through the HOST, never the commenter's own records: resolving from the commenter
    // would circulate a comment the host had declined, rendered as though it sat on their
    // post.
    const { channel, item } = await aChannelWorthReposting(author)

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      () => null,
      () => {},
      hostPublishes([
        { actor: COMMENTER, createdAt: SAID_AT, body: 'worth repeating' },
      ]),
    ).resolve(commentPortal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
    if (outcome.state !== 'resolved') return
    // The post comes too: a comment lifted out of its thread needs the post for context,
    // and the portal resolves both in one pass.
    expect(outcome.item.summary).toBe('worth circulating')
    expect(outcome.comment?.body).toBe('worth repeating')
    expect(outcome.comment?.actor).toBe(COMMENTER)
  })

  it('reports a comment the host no longer publishes as unpublished, not deleted', async () => {
    // Retryable, and that is the difference from a retracted post: a comment's address is
    // derived from who wrote it and when, so nobody can reassign it and one put back comes
    // back where it was. Neutral about WHY — the commenter withdrawing it and the host
    // declining it are indistinguishable from out here.
    const { channel, item } = await aChannelWorthReposting(author)

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      () => null,
      () => {},
      hostPublishes([
        {
          actor: 'did:dht:someone-else',
          createdAt: SAID_AT,
          body: 'a different remark',
        },
      ]),
    ).resolve(commentPortal(channel.channelID, item))

    expect(outcome.state).toBe('unpublished')
    expect(isPermanent(outcome)).toBe(false)
  })

  it('reports an uncached conversation as unreachable rather than as an absence', async () => {
    // The ordinary first pass over a cold portal: the post resolves, the warm that fetches
    // the host's conversations is still in flight, and nothing has been read. Converting
    // that into "the host is not publishing it" is the mistake this codebase has made three
    // times.
    const { channel, item } = await aChannelWorthReposting(author)

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      () => null,
      () => {},
      async () => null,
    ).resolve(commentPortal(channel.channelID, item))

    expect(outcome.state).toBe('unreachable')
  })

  it('leaves a portal to the post itself alone', async () => {
    // Every portal published before comments existed names no comment, so the conversation
    // must never be consulted for one — and a host publishing nothing must not make an
    // ordinary repost unreadable.
    const { channel, item } = await aChannelWorthReposting(author)
    let asked = false

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      () => null,
      () => {},
      async () => {
        asked = true
        return null
      },
    ).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
    expect(asked).toBe(false)
  })

  it('reports a retracted post as deleted', async () => {
    const { channel, item } = await aChannelWorthReposting(author)
    const current = await resolveOrThrow(author, channel)
    const { manifest } = await deletePublishedItem(current, item.id)
    await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('deleted')
  })

  it('reports an un-advertised channel as unavailable', async () => {
    // The post is still there and still readable BY K. What changed is that the author
    // stopped handing K out, which is access withdrawal and is reversible — so it must
    // not read as the retraction that never comes back.
    const { channel, item } = await aChannelWorthReposting(author)
    await advertise([])

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('unavailable')
  })

  it('advertising the channel again brings the post back', async () => {
    const { channel, item } = await aChannelWorthReposting(author)
    await advertise([])
    await advertise([channel])

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('resolved')
  })

  it('reports an unreachable directory as unreachable', async () => {
    // Nothing was read, so nothing is known. Converting that into an absence is the
    // mistake this codebase has already made three times.
    const { channel, item } = await aChannelWorthReposting(author)
    unpublishFakeDirectory(SOURCE_DID)

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('unreachable')
  })

  it('reads the directory held for an author whose packet has aged off', async () => {
    // Read once, so their record is held; then their packet is gone. What the held record
    // advertises still opens.
    const { channel, item } = await aChannelWorthReposting(author)
    await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    unpublishFakeDirectory(SOURCE_DID)

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('resolved')
  })

  it('reports a channel a held directory does not advertise as unreachable', async () => {
    // A held directory predates whatever the author advertised since, so a channel missing
    // from it says nothing about whether they share it.
    const { channel, item } = await aChannelWorthReposting(author)
    await advertise([])
    await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    unpublishFakeDirectory(SOURCE_DID)

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('unreachable')
  })

  it('reports an unresolvable channel pointer as unreachable', async () => {
    // The directory answered, so K is in hand — but the channel's own pointer did not.
    // On the real DHT that is ordinary propagation lag.
    const { channel, item } = await aChannelWorthReposting(author)
    unpublishFakeLocator(channelKeyFromBase64(channel.channelKey))

    const outcome = await makePortalResolver(reader.appKeyHex).resolve(
      portal(channel.channelID, item),
    )
    expect(outcome.state).toBe('unreachable')
  })

  it('reads one directory for many portals into one author', async () => {
    // Cost scales with distinct SOURCES rather than with portal count. Without the
    // resolver's memo a feed carrying ten portals into one channel would pay ten
    // directory reads for what is one.
    const { channel } = await aChannelWorthReposting(author)
    const second = await publishTextPost(author, channel, 'and this one')
    const third = await publishTextPost(author, channel, 'and this')

    vi.mocked(lookUpPerson).mockClear()
    const resolver = makePortalResolver(reader.appKeyHex)
    const outcomes = await Promise.all([
      resolver.resolve(portal(channel.channelID, second)),
      resolver.resolve(portal(channel.channelID, third)),
    ])

    expect(outcomes.map((o) => o.state)).toEqual(['resolved', 'resolved'])
    // The directory, once.
    expect(lookUpPerson).toHaveBeenCalledTimes(1)
  })
})

/** The channel's manifest as published, for a case that needs to rewrite it. */
async function resolveOrThrow(author: FakeAccount, channel: Channel) {
  const manifest = await resolveChannelViaLocator(
    channel.channelKey,
    author.didDht,
  )
  if (!manifest) throw new Error('channel not resolvable')
  return manifest
}

describe('integration: resolving a portal into a channel the reader already holds', () => {
  let app: ReturnType<typeof createFakeApp>
  let author: FakeAccount
  let reader: FakeAccount

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    app = createFakeApp()
    author = app.createAccount({ did: 'did:src', handle: 'src' })
    SOURCE_DID = author.didDht
    reader = app.createAccount({ did: 'did:reader', handle: 'reader' })
  })

  /** The reader's own K for that channel, which is what a subscription is. */
  function subscribedTo(channel: Channel): HeldChannels {
    return ({ channelID }) =>
      channelID === channel.channelID
        ? { channelKey: channel.channelKey }
        : null
  }

  it('reads it with no directory at all', async () => {
    // A subscriber holds K. Asking the author's directory for it answers a question
    // nobody asked, and this is the case where doing so gets it WRONG.
    const { channel, item } = await aChannelWorthReposting(author)
    unpublishFakeDirectory(SOURCE_DID)

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      subscribedTo(channel),
    ).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
  })

  it('reads it even when the author advertises nothing', async () => {
    // THE BUG. Un-advertising revokes DISCOVERY, not access for somebody who was already
    // given the key — and a directory merely lagging behind looks identical from here.
    // Reporting this as unavailable told a reposter their own post had gone.
    const { channel, item } = await aChannelWorthReposting(author)
    await advertise([])

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      subscribedTo(channel),
    ).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
  })

  it('still reports a retract, which holding K cannot argue with', async () => {
    const { channel, item } = await aChannelWorthReposting(author)
    const current = await resolveOrThrow(author, channel)
    const { manifest } = await deletePublishedItem(current, item.id)
    await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      subscribedTo(channel),
    ).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('deleted')
  })

  it('reads a manifest already in hand without touching the network', async () => {
    // Which is what makes a portal to one of your OWN posts free.
    const { channel, item } = await aChannelWorthReposting(author)
    const inHand = await resolveOrThrow(author, channel)
    unpublishFakeDirectory(SOURCE_DID)
    unpublishFakeLocator(channelKeyFromBase64(channel.channelKey))

    vi.mocked(lookUpPerson).mockClear()
    const outcome = await makePortalResolver(reader.appKeyHex, () => ({
      channelKey: channel.channelKey,
      manifest: inHand,
    })).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
    expect(lookUpPerson).not.toHaveBeenCalled()
  })

  it('falls to the author for a channel it holds nothing for', async () => {
    // The two rungs coexist: holding nothing is the case the directory read is for.
    const { channel, item } = await aChannelWorthReposting(author)
    await advertise([])

    const outcome = await makePortalResolver(
      reader.appKeyHex,
      () => null,
    ).resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('unavailable')
  })
})

describe('integration: a portal brings the source’s counts with it', () => {
  let app: ReturnType<typeof createFakeApp>
  let author: FakeAccount
  let reader: FakeAccount

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    app = createFakeApp()
    author = app.createAccount({ did: 'did:src', handle: 'src' })
    SOURCE_DID = author.didDht
    reader = app.createAccount({ did: 'did:reader', handle: 'reader' })
  })

  /** What the source author's own fold published about one of their posts. */
  async function theyCount(channel: Channel, item: ItemRef, count: number) {
    const { engagement_subject } = await import(
      '../../crates/pin-core/pkg/pin_core.js'
    )
    publishFakeTallies(
      author.appKeyHex,
      channelKeyFromBase64(channel.channelKey),
      {
        [engagement_subject(channel.channelID, item.publishedAt, undefined)]: {
          kinds: {
            like: { count, setRoot: 'root-a', sampleActors: ['did:dht:bob'] },
          },
          updatedAt: item.publishedAt,
        },
      },
    )
  }

  /** A resolver warming counts for real, plus the reads to wait on. A row reads the
   *  cache rather than the callback, so a test has to let the write land. */
  function warming(held: HeldChannels = () => null) {
    const reads: Promise<void>[] = []
    const resolver = makePortalResolver(
      reader.appKeyHex,
      held,
      (channelID, channelKey, author) => {
        reads.push(
          warmChannelTallies(FAKE_APP_KEY_HEX, channelID, channelKey, author),
        )
      },
    )
    return { resolver, reads, settled: () => Promise.all(reads) }
  }

  it('caches them for a channel it holds nothing for', async () => {
    // The gap: no loop this identity runs covers a stranger's channel, so nothing else
    // would ever write its counts and the row would render bare beside a post whose
    // counts are plainly published.
    const { channel, item } = await aChannelWorthReposting(author)
    await theyCount(channel, item, 3)

    const { resolver, settled } = warming()
    const outcome = await resolver.resolve(portal(channel.channelID, item))
    await settled()

    expect(outcome.state).toBe('resolved')
    // Read by the item the way a row does, and under the ORIGINAL's channel — which is
    // whose post a portal renders, and so whose subject its counts are filed under.
    const tally = await readTally(FAKE_APP_KEY_HEX, {
      channelID: channel.channelID,
      publishedAt: item.publishedAt,
    })
    expect(tally?.kinds.like?.count).toBe(3)
  })

  it('reads one channel’s counts once for many portals into it', async () => {
    const { channel, item } = await aChannelWorthReposting(author)
    const second = await publishTextPost(author, channel, 'and this one')

    const { resolver, reads } = warming()
    await Promise.all([
      resolver.resolve(portal(channel.channelID, item)),
      resolver.resolve(portal(channel.channelID, second)),
    ])

    // Counts are published per channel rather than per post, so one read serves both
    // rows — the same amortization the directory and manifest memos are for.
    expect(reads).toHaveLength(1)
  })

  it('leaves a channel it already holds to the pass that covers it', async () => {
    // A subscription's counts arrive through the pull loop and an owned channel's
    // through the engagement loop. Reading them here would spend a DHT resolve and a
    // Sia download on work already done.
    const { channel, item } = await aChannelWorthReposting(author)

    const { resolver, reads } = warming(() => ({
      channelKey: channel.channelKey,
    }))
    const outcome = await resolver.resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('resolved')
    expect(reads).toHaveLength(0)
  })

  it('asks for none when the post it names is gone', async () => {
    // The manifest WAS read here, so the channel is reachable and the cheap condition
    // would fire — but a retracted post has no row, and counts are for a row.
    const { channel, item } = await aChannelWorthReposting(author)
    const current = await resolveOrThrow(author, channel)
    const { manifest } = await deletePublishedItem(current, item.id)
    await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)

    const { resolver, reads } = warming()
    const outcome = await resolver.resolve(portal(channel.channelID, item))

    expect(outcome.state).toBe('deleted')
    expect(reads).toHaveLength(0)
  })
})

describe('integration: what may be circulated', () => {
  const POST = {
    channelID: 'host-chan',
    publishedAt: '2026-08-24T08:00:00.000Z',
  }
  const SAID = { actor: COMMENTER, createdAt: SAID_AT }

  // No default on `authorDidDht`: a default replaces an explicitly-passed `undefined`, so
  // the "no author to resolve through" case would silently become the ordinary one.
  function host(
    visibility: 'public' | 'secret' | undefined,
    authorDidDht: string | undefined,
  ) {
    return {
      [POST.channelID]: {
        version: 1,
        name: 'Their channel',
        description: '',
        authorPubkey: 'ed25519:aa',
        authorDidDht,
        publishedAt: POST.publishedAt,
        visibility,
        items: [],
      } as unknown as ChannelManifest,
    }
  }

  it('circulates a comment out of a public channel', async () => {
    expect(
      commentRepostTargetFor(SAID, POST, host('public', 'did:dht:host')),
    ).toEqual({
      didDht: 'did:dht:host',
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      comment: SAID,
    })
  })

  it('refuses to circulate one out of a channel that is not public', async () => {
    // Twitter's and Mastodon's behaviour, and here it is self-enforcing rather than policy:
    // an unlisted channel is not in its author's directory, so a portal to one has nothing
    // to resolve through. Hiding the gesture is honesty about a refusal the mechanism
    // already makes.
    expect(
      commentRepostTargetFor(SAID, POST, host('secret', 'did:dht:host')),
    ).toBeNull()
    // Absent visibility reads as not-public, the safe direction every reader here takes.
    expect(
      commentRepostTargetFor(SAID, POST, host(undefined, 'did:dht:host')),
    ).toBeNull()
  })

  it('refuses when the host channel is unknown or has no author to resolve through', async () => {
    expect(commentRepostTargetFor(SAID, POST, {})).toBeNull()
    expect(
      commentRepostTargetFor(SAID, POST, host('public', undefined)),
    ).toBeNull()
  })

  it('carries the circulated comment onto the feed entry, beside its post', async () => {
    // The post is the row and the comment is what was circulated, so both have to reach the
    // collation. Dropping the comment here would show the POST under a "reposted by" line —
    // a row claiming somebody circulated something they did not.
    const { useFeedStore, renderable } = await import('../stores/feed')
    const key = portalKey({
      didDht: 'did:dht:host',
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      comment: SAID,
    })
    useFeedStore.setState({
      portals: {
        [key]: {
          state: 'resolved',
          item: { publishedAt: POST.publishedAt } as never,
          source: {
            channelID: POST.channelID,
            channelKey: 'k',
            name: 'Their channel',
            authorDidDht: 'did:dht:host',
          },
          comment: {
            kind: 'comment',
            actor: COMMENTER,
            subject: 'sub',
            version: 'v',
            createdAt: SAID_AT,
            sig: 'sig',
            body: 'worth repeating',
            bodyURL: 'sia://body#encryption_key=k',
            attachments: [
              {
                url: 'sia://shot#encryption_key=k',
                mimeType: 'image/png',
                filename: 'shot.png',
                byteSize: 1234,
                contentHash: 'bafkreishot',
              },
            ],
          },
        },
      },
    })
    const shown = renderable(useFeedStore.getState().portals)
    // Everything the thread would show, not just the words: `bodyURL` is what makes the
    // remark keepable and `attachments` are the files its author goes on carrying, so a
    // comment met in the feed and the same comment met in its thread stay one thing.
    expect(shown[key]?.comment).toEqual({
      actor: COMMENTER,
      createdAt: SAID_AT,
      body: 'worth repeating',
      sig: 'sig',
      bodyURL: 'sia://body#encryption_key=k',
      attachments: [
        {
          url: 'sia://shot#encryption_key=k',
          mimeType: 'image/png',
          filename: 'shot.png',
          byteSize: 1234,
          contentHash: 'bafkreishot',
        },
      ],
    })
    // And an ordinary repost carries none, so nothing about it changed.
    const plain = portalKey({
      didDht: 'did:dht:host',
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
    })
    useFeedStore.setState({
      portals: {
        [plain]: {
          state: 'resolved',
          item: { publishedAt: POST.publishedAt } as never,
          source: {
            channelID: POST.channelID,
            channelKey: 'k',
            name: 'Their channel',
            authorDidDht: 'did:dht:host',
          },
        },
      },
    })
    expect(
      renderable(useFeedStore.getState().portals)[plain]?.comment,
    ).toBeUndefined()
  })

  it('puts the circulated comment on the entry the collation builds', async () => {
    // The hand-off between the resolved portal and the row. Without it the entry is an
    // ordinary repost of the post, and the remark that was actually circulated is gone by
    // the time anything renders.
    const { entriesForManifest } = await import('../core/feed')
    const repost = {
      didDht: 'did:dht:host',
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      repostedAt: '2026-08-24T12:00:00.000Z',
      comment: SAID,
    }
    const sub = {
      authorHandle: 'carol.test',
      authorDID: 'did:plc:carol',
      didDht: 'did:dht:carol',
      channelID: 'carol-chan',
      channelKey: 'k',
      addedAt: '2026-08-24T00:00:00.000Z',
    }
    const manifest = {
      version: 1,
      name: 'Carol’s voice',
      description: '',
      authorPubkey: 'ed25519:cc',
      publishedAt: '2026-08-24T12:00:00.000Z',
      items: [],
      reposts: [repost],
    } as unknown as ChannelManifest

    const circulated = {
      item: { publishedAt: POST.publishedAt } as never,
      channel: {
        authorHandle: '',
        authorDidDht: 'did:dht:host',
        channelID: POST.channelID,
        name: 'Their channel',
      },
      comment: {
        actor: COMMENTER,
        createdAt: SAID_AT,
        body: 'worth repeating',
        sig: 'sig',
      },
    }

    const entries = entriesForManifest(sub as never, manifest, {
      [portalKey(repost)]: circulated,
    })
    expect(entries).toHaveLength(1)
    expect(entries[0].comment).toEqual(circulated.comment)
    // And it is still a repost of the post, which is what supplies the row.
    expect(entries[0].repost?.channel.channelID).toBe('carol-chan')
  })

  it('keys a post and a comment on it apart', async () => {
    // Same collision the manifest address had, one layer up: these key the resolved-portal
    // cache and the menu's idea of which of your channels already carry it, so sharing a key
    // would hold one where two belong.
    const post = {
      didDht: 'did:dht:host',
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
    }
    expect(portalKey(post)).not.toBe(portalKey({ ...post, comment: SAID }))
    // And a post's key is exactly what it always was, so nothing already keyed moves.
    expect(portalKey(post)).toBe(
      `did:dht:host/${POST.channelID}/${POST.publishedAt}`,
    )
  })
})
