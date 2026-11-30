// The repost gesture, driven through the real button.
//
// A checkmark is a command to the Curator (`repost` / `unrepost`), which commits the channel
// and keeps the repost endorsement standing while any channel carries the post — both tested
// in `pin_curator::pending`. What this tier owns is the screen's half: the command each press
// sends, the check moving on the press, a second press replacing the first, and the menu
// offering the channels it should and hiding the ones it must.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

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
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import {
  engagement_subject,
  sighting_channel_rkey,
  sighting_collection,
  tally_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { EngagementRow } from '../components/engagement/EngagementRow'
import type { FeedEntry } from '../core/feed'
import { resolveChannelViaLocator } from '../lib/channelLocator'
import { keepPendingCurrent } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  mountAs,
  pendingWork,
  publishTextPost,
  recordOwnChannel,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const SOURCE = 'did:dht:sourceauthor'
const SRC_CHANNEL = 'srcchannel000001'
const POST_AT = '2026-05-01T09:00:00.000Z'

/** A post by somebody else, as the feed presents it: a public channel with a did:dht
 *  author, which is what makes it repostable at all. */
function theirPost(): FeedEntry {
  return {
    item: {
      id: 'obj1',
      itemURL: 'sia://fake/obj1#k=obj1',
      type: 'text',
      title: '',
      summary: 'worth circulating',
      publishedAt: POST_AT,
      mimeType: 'text/markdown',
      byteSize: 17,
    },
    channel: {
      authorHandle: '',
      authorDidDht: SOURCE,
      channelID: SRC_CHANNEL,
      name: 'Their channel',
    },
  }
}

const TARGET = { didDht: SOURCE, channelID: SRC_CHANNEL, publishedAt: POST_AT }

const stops: (() => void)[] = []

/** The channels as the Curator holds them, so a command naming one is accepted, and the
 *  pending commands read back as the app reads them. */
async function curatorOwns(
  me: FakeAccount,
  channels: { channelKey: string; name: string }[],
) {
  await restoredAs(me)
  for (const c of channels)
    await recordOwnChannel(me, {
      channelKey: c.channelKey,
      name: c.name,
      visibility: 'public',
      showOnProfile: true,
    })
  stops.push(keepPendingCurrent(me.appKeyHex))
}

function resetAll() {
  resetAllStores()
  usePendingStore.setState({ commands: [] })
  docStore.clear()
}

function stopAll() {
  for (const stop of stops.splice(0)) stop()
  cleanup()
}

const INPUT = {
  item: theirPost().item,
  channel: { authorHandle: '', channelID: SRC_CHANNEL, name: 'Their channel' },
  target: { channelID: SRC_CHANNEL, publishedAt: POST_AT },
}

/** The source channel as the reader knows it — public, so the gesture is offered. */
function knowSourceIsPublic(visibility: 'public' | 'secret' = 'public') {
  useFeedStore.getState().setManifest(SRC_CHANNEL, {
    version: 1,
    name: 'Their channel',
    description: '',
    authorPubkey: 'pubkey',
    authorDidDht: SOURCE,
    publishedAt: POST_AT,
    visibility,
    items: [],
  })
}

/** Sign in as somebody with one channel of their own to circulate things through. */
async function withOwnChannel(app: ReturnType<typeof createFakeApp>) {
  const me: FakeAccount = app.createAccount({
    did: 'did:plc:me',
    handle: 'me.test',
  })
  const mine = await authorCreateChannel(me, { name: 'My channel' })
  mountAs(me, {
    myChannels: [
      {
        channelID: mine.channelID,
        channelKey: mine.channelKey,
        name: 'My channel',
      },
    ],
  })
  useFeedStore.getState().setManifest(mine.channelID, mine.manifest)
  await curatorOwns(me, [{ channelKey: mine.channelKey, name: 'My channel' }])
  return { me, mine }
}

const repostButton = () => screen.getByRole('button', { name: 'Repost' })

const pickOne = (name: RegExp) =>
  userEvent.click(screen.getByRole('menuitemcheckbox', { name }))

describe('integration: the repost gesture', () => {
  let app: ReturnType<typeof createFakeApp>

  beforeEach(() => {
    resetAll()
    app = createFakeApp()
  })

  afterEach(stopAll)

  it('asks the Curator to circulate it in the channel the reader picks', async () => {
    const { mine } = await withOwnChannel(app)
    knowSourceIsPublic()

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    await userEvent.click(repostButton())
    await pickOne(/My channel/)

    await waitFor(() =>
      expect(pendingWork()).toEqual([
        expect.objectContaining({
          verb: 'repost',
          channelID: mine.channelID,
          target: TARGET,
          cachedName: 'Their channel',
        }),
      ]),
    )
  })

  it('checks the channel and lights the gesture on the press', async () => {
    await withOwnChannel(app)
    knowSourceIsPublic()

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    expect(repostButton()).toHaveAttribute('aria-pressed', 'false')
    await userEvent.click(repostButton())
    await pickOne(/My channel/)

    // Nothing has committed — no pending loop runs here — and the check is already on.
    expect(
      screen.getByRole('menuitemcheckbox', { name: /My channel/ }),
    ).toHaveAttribute('aria-checked', 'true')
    expect(repostButton()).toHaveAttribute('aria-pressed', 'true')
  })

  it('unchecking replaces the repost still pending, so the last press lands', async () => {
    const { mine } = await withOwnChannel(app)
    knowSourceIsPublic()

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    await userEvent.click(repostButton())
    const row = () =>
      screen.getByRole('menuitemcheckbox', { name: /My channel/ })
    await userEvent.click(row())
    await waitFor(() => expect(row()).toHaveAttribute('aria-checked', 'true'))

    await userEvent.click(row())
    expect(row()).toHaveAttribute('aria-checked', 'false')
    await waitFor(() =>
      expect(pendingWork()).toEqual([
        { verb: 'unrepost', channelID: mine.channelID, target: TARGET },
      ]),
    )
  })

  it('shows which of your channels already carry it', async () => {
    const { mine } = await withOwnChannel(app)
    knowSourceIsPublic()
    useFeedStore.getState().setManifest(mine.channelID, {
      ...mine.manifest,
      reposts: [
        {
          didDht: SOURCE,
          channelID: SRC_CHANNEL,
          publishedAt: POST_AT,
          repostedAt: '2026-06-01T00:00:00.000Z',
        },
      ],
    })

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    await userEvent.click(repostButton())
    expect(
      screen.getByRole('menuitemcheckbox', { name: /My channel/ }),
    ).toHaveAttribute('aria-checked', 'true')
  })

  it('offers nothing for a post in an unlisted channel', async () => {
    // Circulating it would publish the channel's existence, and the portal could not
    // resolve anyway. Hiding the gesture says out loud what the mechanism would do.
    await withOwnChannel(app)
    knowSourceIsPublic('secret')

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    expect(screen.queryByRole('button', { name: 'Repost' })).toBeNull()
  })

  it('offers it on a channel page this identity does not read', async () => {
    // A channel only browsed has its manifest on screen, never in the read set — and it is
    // as public as one this identity follows.
    await withOwnChannel(app)
    knowSourceIsPublic()
    const browsed = useFeedStore.getState().manifests[SRC_CHANNEL]
    useFeedStore.setState((s) => {
      const { [SRC_CHANNEL]: _, ...manifests } = s.manifests
      return { manifests }
    })
    useFeedStore.getState().show('channel-page', { [SRC_CHANNEL]: browsed })

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    expect(repostButton()).toBeInTheDocument()
  })

  it('offers it on a post page whose channel only a visit recorded', async () => {
    // A post opened from a channel this identity does not read: the page holds no manifest,
    // and the sighting the visit wrote is what says the channel is public.
    await withOwnChannel(app)
    docStore.set(
      `${sighting_collection()}/${sighting_channel_rkey(SRC_CHANNEL)}`,
      new TextEncoder().encode(
        JSON.stringify({
          channelKey: 'k',
          name: 'Their channel',
          author: SOURCE,
          visibility: 'public',
          people: [],
        }),
      ),
    )

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    expect(await screen.findByRole('button', { name: 'Repost' })).toBeVisible()
  })

  it('keeps the gesture and says why, with no channel of its own', async () => {
    // Taking the button away would take the COUNT with it, and the count is everybody's
    // — it says nothing about whether this identity can repost.
    const me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
    knowSourceIsPublic()

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    await userEvent.click(repostButton())
    expect(screen.getByText(/Create a channel to repost/)).toBeInTheDocument()
  })

  it('does not offer the channel a post is already in', async () => {
    // Self-repost is allowed — posting to one voice and circulating through another is
    // a headline use — but a channel cannot repost into itself.
    const me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
    const mine = await authorCreateChannel(me, { name: 'My channel' })
    await publishTextPost(me, mine, 'my own post')
    mountAs(me, {
      myChannels: [
        {
          channelID: mine.channelID,
          channelKey: mine.channelKey,
          name: 'My channel',
        },
      ],
    })
    const published = await resolveChannelViaLocator(
      mine.channelKey,
      useAuthStore.getState().myDidDht ?? '',
    )
    if (!published) throw new Error('not resolvable')
    useFeedStore.getState().setManifest(mine.channelID, published)

    const own: FeedEntry = {
      item: published.items[0],
      channel: {
        authorHandle: '',
        authorDidDht: SOURCE,
        channelID: mine.channelID,
        name: 'My channel',
      },
    }
    render(
      <EngagementRow
        input={{
          item: own.item,
          channel: {
            authorHandle: '',
            channelID: mine.channelID,
            name: 'My channel',
          },
          target: {
            channelID: mine.channelID,
            publishedAt: own.item.publishedAt,
          },
        }}
        entry={own}
      />,
    )
    // The only channel this identity owns is the one holding the post, so there is
    // nowhere left to send it — which the menu says rather than the gesture disappearing.
    await userEvent.click(repostButton())
    expect(
      screen.getByText(/No other channel to repost this to/),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('menuitemcheckbox', { name: /My channel/ }),
    ).toBeNull()
  })
})

/** Sign in with two channels, so "first" and "last" are distinguishable. */
async function withTwoChannels(app: ReturnType<typeof createFakeApp>) {
  const me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
  const first = await authorCreateChannel(me, { name: 'First channel' })
  const second = await authorCreateChannel(me, { name: 'Second channel' })
  mountAs(me, {
    myChannels: [
      {
        channelID: first.channelID,
        channelKey: first.channelKey,
        name: 'First channel',
      },
      {
        channelID: second.channelID,
        channelKey: second.channelKey,
        name: 'Second channel',
      },
    ],
  })
  useFeedStore.getState().setManifest(first.channelID, first.manifest)
  useFeedStore.getState().setManifest(second.channelID, second.manifest)
  await curatorOwns(me, [
    { channelKey: first.channelKey, name: 'First channel' },
    { channelKey: second.channelKey, name: 'Second channel' },
  ])
  return { me, first, second }
}

const pick = (name: RegExp) =>
  userEvent.click(screen.getByRole('menuitemcheckbox', { name }))

// --- what the number beside the recycle means -------------------------------------

/** Put a repost count in the cache the way the Curator's loops would. */
function cacheRepostCount(n: number) {
  const subject = engagement_subject(SRC_CHANNEL, POST_AT, undefined)
  docStore.set(
    `tally/${tally_rkey(SRC_CHANNEL, subject)}`,
    new TextEncoder().encode(
      JSON.stringify({
        kinds: { repost: { count: n, setRoot: 'root', sampleActors: [] } },
        updatedAt: '2099-01-01T00:00:00.000Z',
      }),
    ),
  )
}

describe('integration: the repost count', () => {
  let app: ReturnType<typeof createFakeApp>

  beforeEach(() => {
    resetAll()
    app = createFakeApp()
  })

  afterEach(stopAll)

  it('shows how many identities circulate it, not how many of your channels do', async () => {
    // The distinction the whole actor-keyed model rests on. Your own channels are the
    // checkmarks in the menu; the number is everybody, and it comes from the author's
    // published tally the same way the heart's and the pin's do.
    await withTwoChannels(app)
    knowSourceIsPublic()
    cacheRepostCount(7)

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    await waitFor(() => expect(screen.getByText('7')).toBeInTheDocument())

    await userEvent.click(repostButton())
    await pick(/First channel/)
    await waitFor(() =>
      expect(
        screen.getByRole('menuitemcheckbox', { name: /First channel/ }),
      ).toHaveAttribute('aria-checked', 'true'),
    )

    // Still the author's number. One of two channels carrying it is not the count.
    expect(screen.getByText('7')).toBeInTheDocument()
    expect(screen.queryByText('1')).toBeNull()
  })

  it('shows nothing when nobody circulates it', async () => {
    // Absent and zero read the same to a reader, and absent is by far the more common.
    await withTwoChannels(app)
    knowSourceIsPublic()

    render(<EngagementRow input={INPUT} entry={theirPost()} />)
    expect(screen.queryByText('0')).toBeNull()
  })
})

describe('integration: circulating your own post', () => {
  let app: ReturnType<typeof createFakeApp>

  beforeEach(() => {
    resetAll()
    app = createFakeApp()
  })

  afterEach(stopAll)

  it('offers your other channels for a post in one of them', async () => {
    // Posting to one voice and circulating through another is a headline use of
    // channel-as-voice, so a post in your own channel carries the gesture like any other.
    const { me, first, second } = await withTwoChannels(app)
    await publishTextPost(me, first, 'my own post')
    const published = await resolveChannelViaLocator(
      first.channelKey,
      useAuthStore.getState().myDidDht ?? '',
    )
    if (!published) throw new Error('not resolvable')
    useFeedStore.getState().setManifest(first.channelID, published)

    const mine: FeedEntry = {
      item: published.items[0],
      channel: {
        authorHandle: '',
        authorDidDht: 'did:dht:me',
        channelID: first.channelID,
        name: 'First channel',
      },
    }
    render(
      <EngagementRow
        input={{
          item: mine.item,
          channel: {
            authorHandle: '',
            channelID: first.channelID,
            name: 'First channel',
          },
          target: {
            channelID: first.channelID,
            publishedAt: mine.item.publishedAt,
          },
        }}
        entry={mine}
      />,
    )

    await userEvent.click(repostButton())
    // The other one is offered; the one it is already in is not.
    expect(
      screen.getByRole('menuitemcheckbox', { name: /Second channel/ }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('menuitemcheckbox', { name: /First channel/ }),
    ).toBeNull()

    await pick(/Second channel/)
    await waitFor(() =>
      expect(pendingWork()).toEqual([
        expect.objectContaining({
          verb: 'repost',
          channelID: second.channelID,
          target: {
            didDht: 'did:dht:me',
            channelID: first.channelID,
            publishedAt: published.items[0].publishedAt,
          },
        }),
      ]),
    )
  })
})
