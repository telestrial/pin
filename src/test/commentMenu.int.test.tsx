// The ⋯ on a comment, in a thread and on the comment's own page: your own comment taken
// back, naming what it was said on — the post, or the comment it replies to — and anybody
// else's muted or blocked. Taking it back from its own page leaves that page.

import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
const sent = vi.hoisted(() => [] as unknown[])
vi.mock('../lib/api', async () => {
  const fake = (await import('./fakeModules')).fakeApiModule()
  return {
    ...fake,
    call: (command: unknown, id?: string) => {
      sent.push(command)
      return fake.call(command as never, id)
    },
  }
})
vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/moderation', () => ({
  setModeration: async () => true,
  readModeration: async () => ({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  }),
  moderationCollections: async () => ['block'],
}))

import { Home, type View } from '../components/Home'
import { buildPostURL } from '../core/channels'
import type { FeedEntry } from '../core/feed'
import type { ChannelManifest, ItemRef } from '../core/types'
import { threadSubject } from '../lib/channelConversations'
import { putRecord } from '../lib/docs'
import type { EndorsedItem } from '../lib/engagement'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { fakeDocStore as docStore } from './fakeModules'
import {
  authorCreateChannel,
  createFakeApp,
  type FakeAccount,
  mountAs,
  publishTextPost,
  recordOwnChannel,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

let me: FakeAccount
let channel: { channelID: string; channelKey: string }
let post: ItemRef
const stops: (() => void)[] = []

const HEAD_AT = '2026-12-01T00:00:00.000Z'
const REPLY_AT = '2026-12-02T00:00:00.000Z'

function comment(actor: string, createdAt: string, body: string) {
  return {
    kind: 'comment',
    actor,
    subject: 's',
    version: 'v',
    createdAt,
    sig: `sig-${createdAt}`,
    body,
  }
}

/** Publish a conversation on `item`, the way the host's fold leaves one in the doc. */
async function conversation(
  item: EndorsedItem,
  comments: ReturnType<typeof comment>[],
) {
  const { thread_rkey } = await import('../../crates/pin-core/pkg/pin_core.js')
  await putRecord(
    'thread',
    thread_rkey(item.channelID, await threadSubject(item)),
    new TextEncoder().encode(
      JSON.stringify({ comments, updatedAt: HEAD_AT, withheld: [] }),
    ),
  )
}

function page(start: View) {
  let current = start
  function Page() {
    const [view, setView] = useState<View>(current)
    current = view
    return <Home view={view} setView={setView} />
  }
  render(<Page />)
  return () => current
}

describe('integration: the ⋯ on a comment', () => {
  beforeEach(async () => {
    resetAllStores()
    sent.length = 0
    const app = createFakeApp()
    me = app.createAccount({ did: 'did:plc:me', handle: 'me.test' })
    const created = await authorCreateChannel(me, { name: 'Mine' })
    channel = { channelID: created.channelID, channelKey: created.channelKey }
    post = await publishTextPost(me, channel, 'the post')
    mountAs(me)
    stops.push(await settingsFromCurator(me))
    await recordOwnChannel(me, {
      channelKey: channel.channelKey,
      name: 'Mine',
      visibility: 'public',
      showOnProfile: true,
    })
    // A channel that takes comments, so the post's page draws its conversation.
    useFeedStore.setState({
      manifests: {
        [channel.channelID]: {
          version: 1,
          name: 'Mine',
          description: '',
          authorPubkey: 'ed25519:aa',
          authorDidDht: me.didDht,
          publishedAt: post.publishedAt,
          visibility: 'public',
          comments: true,
          items: [post],
        } as ChannelManifest,
      },
    })
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
  })

  afterEach(() => {
    for (const stop of stops.splice(0)) stop()
    for (const key of [...docStore.keys()]) {
      if (key.startsWith('thread/')) docStore.delete(key)
    }
    cleanup()
    vi.restoreAllMocks()
  })

  const onPost = () => ({
    channelID: channel.channelID,
    publishedAt: post.publishedAt,
  })
  const entry = (): FeedEntry => ({
    item: post,
    channel: {
      authorHandle: '',
      authorDidDht: me.didDht,
      channelID: channel.channelID,
      name: 'Mine',
    },
  })

  it('takes your comment on a post back from its own page, and leaves the page', async () => {
    await conversation(onPost(), [comment(me.didDht, HEAD_AT, 'my remark')])
    const reading: View = {
      kind: 'reading',
      entry: entry(),
      returnTo: { kind: 'idle' },
    }
    const current = page(reading)

    await userEvent.click(await screen.findByText('my remark'))
    await waitFor(() => expect(current().kind).toBe('reading-comment'))
    const remove = async () => {
      await userEvent.click(screen.getByRole('button', { name: 'More' }))
      await userEvent.click(
        screen.getByRole('menuitem', { name: 'Remove comment' }),
      )
    }

    // Backing out of the question takes nothing back.
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false)
    await remove()
    expect(confirm).toHaveBeenCalledWith('Remove this comment?')
    expect(sent).toEqual([])
    expect(current().kind).toBe('reading-comment')

    confirm.mockReturnValue(true)
    await remove()
    await waitFor(() => expect(current()).toBe(reading))
    expect(sent).toContainEqual({
      verb: 'withdraw-comment',
      on: onPost(),
      commentID: expect.any(String),
    })
  })

  it('names the comment a reply was said on when taking the reply back', async () => {
    const head = comment(me.didDht, HEAD_AT, 'the head')
    const onHead = {
      ...onPost(),
      comment: { actor: me.didDht, createdAt: HEAD_AT },
    }
    await conversation(onHead, [comment(me.didDht, REPLY_AT, 'my reply')])
    const current = page({
      kind: 'reading-comment',
      comment: head,
      post: onPost(),
      on: onPost(),
      channel: entry().channel,
      returnTo: { kind: 'idle' },
    })

    await userEvent.click(await screen.findByText('my reply'))
    await waitFor(() =>
      expect(current()).toMatchObject({
        kind: 'reading-comment',
        comment: { createdAt: REPLY_AT },
      }),
    )
    // The reply's page shows only the reply, so its ⋯ is the one there.
    vi.spyOn(window, 'confirm').mockReturnValue(true)
    await userEvent.click(screen.getByRole('button', { name: 'More' }))
    await userEvent.click(
      screen.getByRole('menuitem', { name: 'Remove comment' }),
    )
    await waitFor(() =>
      expect(sent).toContainEqual({
        verb: 'withdraw-comment',
        on: onHead,
        commentID: expect.any(String),
      }),
    )
  })

  it('copies a link to a comment, naming the post it sits under', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    })
    await conversation(onPost(), [
      comment('did:dht:dave', HEAD_AT, 'their remark'),
    ])
    page({ kind: 'reading', entry: entry(), returnTo: { kind: 'idle' } })

    await screen.findByText('their remark')
    const row = screen.getByText('their remark').closest('li') as HTMLElement
    await userEvent.click(within(row).getByRole('button', { name: 'More' }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }))
    expect(writeText).toHaveBeenCalledWith(
      buildPostURL(me.didDht, channel.channelKey, {
        publishedAt: post.publishedAt,
        comment: { actor: 'did:dht:dave', createdAt: HEAD_AT },
      }),
    )
  })

  it('offers muting and blocking on somebody else’s comment, and no remove', async () => {
    await conversation(onPost(), [
      comment('did:dht:dave', HEAD_AT, 'their remark'),
    ])
    page({ kind: 'reading', entry: entry(), returnTo: { kind: 'idle' } })

    await screen.findByText('their remark')
    const row = screen.getByText('their remark').closest('li') as HTMLElement
    await userEvent.click(within(row).getByRole('button', { name: 'More' }))
    expect(
      screen.getByRole('menuitem', { name: /^Block @/ }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('menuitem', { name: 'Remove comment' }),
    ).toBeNull()
  })
})
