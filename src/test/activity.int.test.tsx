// The Activity page and its sidebar count.
//
// What the list holds and whether each item is unread is the Curator's — Rust, tested in
// pin-curator and through the browser in the sync tier — so this tier stubs the seam and
// covers what the page does with an answer: the words each row says, where pressing it
// goes — a comment or a mention to that comment's own page, never to whoever wrote it — that
// arriving marks what was shown and only that, that the rows new on arrival stay marked
// new, and the count on the sidebar entry.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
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

type Page = {
  items: import('../lib/activity').ActivityItem[]
  total: number
  unread: number
}
const pages: Page[] = []
const readActivity = vi.fn(
  async (_hex: string, _offset: number, _limit: number): Promise<Page> =>
    pages.length > 1 ? (pages.shift() as Page) : (pages[0] as Page),
)
const markActivityShown = vi.fn(async (..._args: unknown[]) => 0)
vi.mock('../lib/activity', () => ({
  readActivity: (...a: [string, number, number]) => readActivity(...a),
  markActivityShown: (...a: unknown[]) => markActivityShown(...a),
  activityCollections: async () => [],
}))

import {
  comment_collection,
  comment_subject,
  engagement_subject,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ActivityView } from '../components/ActivityView'
import { Sidebar } from '../components/Sidebar'
import type { FeedEntry } from '../core/feed'
import type { ItemRef } from '../core/types'
import type { ActivityItem } from '../lib/activity'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const ME = 'did:dht:me'
const ALICE = 'did:dht:alice'
const BOB = 'did:dht:bob'
const CAROL = 'did:dht:carol'
const CHANNEL = 'mynoteschannel01'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const POSTED = '2026-10-01T00:00:00.000Z'

const entry: FeedEntry = {
  item: {
    id: 'item-1',
    itemURL: 'sia://post',
    type: 'text',
    title: '',
    summary: 'hello world',
    publishedAt: POSTED,
    mimeType: 'text/plain',
    byteSize: 11,
  } satisfies ItemRef,
  channel: {
    authorHandle: '',
    authorDidDht: ME,
    channelID: CHANNEL,
    name: 'Notes',
  },
}

function item(
  kind: string,
  actor: string,
  subject: string,
  unread: boolean,
  extra: Partial<ActivityItem> = {},
): ActivityItem {
  return {
    kind,
    actor,
    subject,
    unread,
    receivedAt: '2026-10-09T00:00:00.000Z',
    instance: 'desk',
    record: { createdAt: '2026-10-09T00:00:00.000Z' },
    ...extra,
  }
}

describe('integration: the Activity page', () => {
  let post: string
  let myComment: string

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    pages.length = 0
    readActivity.mockClear()
    markActivityShown.mockClear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useAuthStore.setState({
      myDidDht: ME,
      myChannels: [
        {
          channelID: CHANNEL,
          channelKey: KEY,
          name: 'Notes',
          createdAt: POSTED,
          visibility: 'public',
        },
      ],
    })
    useFeedStore.setState({ entries: [entry] })
    post = engagement_subject(CHANNEL, POSTED, undefined)
    // A comment of mine on my own post, held where the page reads them from.
    const mine = {
      actor: ME,
      subject: post,
      createdAt: '2026-10-02T00:00:00.000Z',
      body: 'my aside',
    }
    myComment = comment_subject(ME, mine.createdAt)
    docStore.set(
      `${comment_collection()}/${post}:${myComment}`,
      new TextEncoder().encode(JSON.stringify(mine)),
    )
  })
  afterEach(cleanup)

  it('says who did what, opens what it was done to, and marks what it showed', async () => {
    const like = item('like', ALICE, post, true)
    const follow = item('follow', BOB, CHANNEL, false)
    const replyRecord = {
      actor: CAROL,
      createdAt: '2026-10-09T00:00:00.000Z',
      sig: 'carols',
      body: 'agreed',
    }
    const reply = item('comment', CAROL, myComment, true, {
      record: replyRecord,
    })
    const onComment = item('pin', BOB, myComment, false)
    pages.push({ items: [like, follow, reply, onComment], total: 4, unread: 2 })
    const onOpenEntry = vi.fn()
    const onHandleClick = vi.fn()
    render(
      <ActivityView onOpenEntry={onOpenEntry} onHandleClick={onHandleClick} />,
    )

    await screen.findByText('liked your post · “hello world”')
    expect(screen.getByText('followed Notes')).toBeTruthy()
    expect(
      await screen.findByText('replied to your comment · “agreed”'),
    ).toBeTruthy()
    expect(screen.getByText('pinned your comment · “my aside”')).toBeTruthy()
    expect(screen.getAllByTitle('New since you last looked')).toHaveLength(2)

    await waitFor(() => expect(markActivityShown).toHaveBeenCalledTimes(1))
    expect(markActivityShown.mock.calls[0]?.[1]).toEqual([
      like,
      follow,
      reply,
      onComment,
    ])

    const user = userEvent.setup()
    await user.click(screen.getByText('liked your post · “hello world”'))
    expect(onOpenEntry).toHaveBeenCalledWith(entry)
    await user.click(screen.getByText('replied to your comment · “agreed”'))
    await waitFor(() =>
      expect(
        onOpenEntry,
        'a reply opens on its own page, under the post it is on',
      ).toHaveBeenLastCalledWith({
        item: entry.item,
        channel: entry.channel,
        comment: expect.objectContaining({ actor: CAROL, body: 'agreed' }),
      }),
    )
    await user.click(screen.getByText('pinned your comment · “my aside”'))
    await waitFor(() =>
      expect(
        onOpenEntry,
        'what is done to my comment opens my comment',
      ).toHaveBeenLastCalledWith({
        item: entry.item,
        channel: entry.channel,
        comment: expect.objectContaining({ actor: ME, body: 'my aside' }),
      }),
    )
    expect(onHandleClick).not.toHaveBeenCalled()
    await user.click(screen.getByText('followed Notes'))
    expect(onHandleClick).toHaveBeenCalledWith(BOB)
  })

  it('opens a mention at the comment it was made in, wherever that is', async () => {
    // Somebody else's post, which this identity reads.
    const theirs: FeedEntry = {
      item: {
        ...entry.item,
        id: 'item-2',
        publishedAt: '2026-10-03T00:00:00.000Z',
      },
      channel: {
        authorHandle: '',
        authorDidDht: ALICE,
        channelID: 'alicechannel0001',
        name: 'Alice',
      },
    }
    useFeedStore.setState({ entries: [entry, theirs] })
    const mention = item('mention', CAROL, 'alicespostsubject', true, {
      record: {
        actor: CAROL,
        createdAt: '2026-10-09T00:00:00.000Z',
        sig: 'carols',
        body: '@me look',
        post: {
          didDht: ALICE,
          channelID: theirs.channel.channelID,
          publishedAt: theirs.item.publishedAt,
        },
      },
    })
    // A comment signed before comments named their post: nowhere to go.
    const lost = item('mention', BOB, 'somewhere', true, {
      record: {
        actor: BOB,
        createdAt: '2026-10-08T00:00:00.000Z',
        sig: 'bobs',
        body: '@me old',
      },
    })
    // And a POST of hers that names me, which has no record of its own — only where it is.
    const inPost = item('mention', ALICE, 'hersubject', true, {
      record: undefined,
      post: {
        didDht: ALICE,
        channelID: theirs.channel.channelID,
        publishedAt: theirs.item.publishedAt,
      },
    })
    pages.push({ items: [mention, lost, inPost], total: 3, unread: 3 })
    const onOpenEntry = vi.fn()
    const onHandleClick = vi.fn()
    render(
      <ActivityView onOpenEntry={onOpenEntry} onHandleClick={onHandleClick} />,
    )

    const user = userEvent.setup()
    await user.click(await screen.findByText('mentioned you · “@me look”'))
    await waitFor(() =>
      expect(onOpenEntry).toHaveBeenCalledWith({
        item: theirs.item,
        channel: theirs.channel,
        comment: expect.objectContaining({ actor: CAROL, body: '@me look' }),
      }),
    )
    await user.click(screen.getByText('mentioned you · “@me old”'))
    expect(onOpenEntry).toHaveBeenCalledTimes(1)
    await user.click(
      screen.getByText('mentioned you in a post · “hello world”'),
    )
    await waitFor(() =>
      expect(onOpenEntry).toHaveBeenLastCalledWith({
        item: theirs.item,
        channel: theirs.channel,
      }),
    )
    expect(
      onHandleClick,
      'a mention never opens the person who made it',
    ).not.toHaveBeenCalled()
  })

  it('keeps what was new on arrival marked, and marks only what Show more adds', async () => {
    const like = item('like', ALICE, post, true)
    const older = item('pin', CAROL, post, false)
    pages.push({ items: [like], total: 2, unread: 1 })
    // Read again once more is asked for: the like is seen now, and the next one shows.
    pages.push({
      items: [{ ...like, unread: false }, older],
      total: 2,
      unread: 0,
    })
    render(<ActivityView onOpenEntry={() => {}} onHandleClick={() => {}} />)
    await screen.findByText('liked your post · “hello world”')
    await waitFor(() => expect(markActivityShown).toHaveBeenCalledTimes(1))

    await userEvent.setup().click(screen.getByText('Show more'))
    await screen.findByText('pinned your post · “hello world”')
    expect(
      screen.getAllByTitle('New since you last looked'),
      'the like is still marked new, having been new when the page opened',
    ).toHaveLength(1)
    await waitFor(() => expect(markActivityShown).toHaveBeenCalledTimes(2))
    expect(markActivityShown.mock.calls[1]?.[1]).toEqual([older])
  })

  it('shows the unread count on the sidebar entry', async () => {
    pages.push({ items: [], total: 5, unread: 3 })
    render(
      <Sidebar
        onHome={() => {}}
        onActivity={() => {}}
        onCurate={() => {}}
        onSettings={() => {}}
        onCreate={() => {}}
        onOpenLink={() => {}}
        onSeeAll={() => {}}
        onChannelClick={() => {}}
      />,
    )
    expect(
      (await screen.findByTitle('New since you last looked')).textContent,
    ).toBe('3')
    expect(readActivity).toHaveBeenCalledWith(expect.any(String), 0, 0)
  })
})
