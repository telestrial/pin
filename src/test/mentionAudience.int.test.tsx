// Who the mention picker offers on a channel that is not public.
//
// Delivery already refuses to point anybody outside a members-only channel at a post or a
// comment there, so a mention of an outsider is one that never arrives — or, without that
// refusal, one that leaks the channel. The picker is where an honest client avoids making
// one: it offers the people inside, worked out from what the writer can see of the channel.

import { render, renderHook, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
// Reachable through the graph, and neither a member of anything below.
vi.mock('../lib/people', () => ({
  mentionCandidates: async () => [
    {
      did: 'did:dht:alice',
      handle: 'alice.test',
      username: 'alice',
      distance: 0,
    },
    { did: 'did:dht:bob', handle: 'bob.test', username: 'bob', distance: 1 },
  ],
}))
const auditFollowers = vi.fn(async (..._a: unknown[]) =>
  JSON.stringify({ count: 1, followers: ['did:dht:fern'], problems: [] }),
)
vi.mock('../lib/channelLocatorNative', () => ({
  auditFollowers: (...a: unknown[]) => auditFollowers(...a),
}))
vi.mock('../lib/channelConversations', () => ({
  readConversation: async () => ({
    comments: [{ actor: 'did:dht:gil' }, { actor: 'did:dht:me' }],
    updatedAt: '',
    withheld: [],
  }),
}))

import { members_collection } from '../../crates/pin-core/pkg/pin_core.js'
import { Composer } from '../components/Composer'
import { ensureWasm } from '../core/wasm'
import { useMentionAudience } from '../lib/hooks/useMentionAudience'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const ME = 'did:dht:me'
const AUTHOR = 'did:dht:author'
const CHANNEL = 'theirchannel0001'
const MINE = 'mychannel0000001'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const POSTED = '2026-10-01T00:00:00.000Z'

function theirs(visibility: 'public' | 'private' | 'secret' | undefined) {
  useFeedStore.setState({
    manifests: {
      [CHANNEL]: {
        channelID: CHANNEL,
        name: 'theirs',
        items: [],
        publishedAt: POSTED,
        visibility,
        authorDidDht: AUTHOR,
      } as never,
    },
  })
  useAuthStore.setState({
    subscriptions: [
      { channelID: CHANNEL, channelKey: KEY, didDht: AUTHOR } as never,
    ],
  })
}

async function seat(did: string, id: string, removedAt?: string) {
  await ensureWasm()
  docStore.set(
    `${members_collection()}/${MINE}:${id}`,
    new TextEncoder().encode(
      JSON.stringify({
        id,
        did,
        encKey: 'k',
        leaf: 0,
        addedAt: POSTED,
        ...(removedAt ? { removedAt } : {}),
      }),
    ),
  )
}

async function audienceOf(target: { channelID: string; publishedAt?: string }) {
  const { result } = renderHook(() => useMentionAudience(target))
  // Restricted at once, then filled in.
  await waitFor(() => expect(result.current?.size).toBeGreaterThan(0))
  return [...(result.current ?? [])].sort()
}

describe('integration: who a mention may name', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    auditFollowers.mockClear()
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useAuthStore.setState({ myDidDht: ME })
  })

  it('names anybody on a public channel', () => {
    theirs('public')
    const { result } = renderHook(() =>
      useMentionAudience({ channelID: CHANNEL }),
    )
    expect(result.current).toBeNull()
  })

  it('offers the author of a Secret channel its standing members', async () => {
    useAuthStore.setState({
      myChannels: [
        {
          channelID: MINE,
          channelKey: KEY,
          name: 'mine',
          createdAt: POSTED,
          visibility: 'secret',
        },
      ],
    })
    await seat('did:dht:dave', '0d2563529303cbd20a35eb16da1e4c0a')
    await seat('did:dht:eve', 'ffeeddccbbaa99887766554433221100', POSTED)
    expect(await audienceOf({ channelID: MINE })).toEqual(['did:dht:dave'])
  })

  it('offers a member of a Private channel its author, its followers and its speakers', async () => {
    theirs('private')
    expect(
      await audienceOf({ channelID: CHANNEL, publishedAt: POSTED }),
    ).toEqual([AUTHOR, 'did:dht:fern', 'did:dht:gil'])
  })

  it('offers a member of a Secret channel the same, a follow there being visible to members', async () => {
    theirs('secret')
    expect(
      await audienceOf({ channelID: CHANNEL, publishedAt: POSTED }),
    ).toEqual([AUTHOR, 'did:dht:fern', 'did:dht:gil'])
  })

  it('offers the author and the speakers when no follower list is published', async () => {
    theirs('secret')
    auditFollowers.mockResolvedValueOnce(null as never)
    expect(
      await audienceOf({ channelID: CHANNEL, publishedAt: POSTED }),
    ).toEqual([AUTHOR, 'did:dht:gil'])
  })

  it('restricts a channel whose visibility it does not know', async () => {
    const { result } = renderHook(() =>
      useMentionAudience({ channelID: 'nobodyknows00001' }),
    )
    await waitFor(() => expect(result.current).not.toBeNull())
  })

  it('offers only the audience in the picker, not whoever the graph reaches', async () => {
    theirs('secret')
    render(
      <Composer
        avatar={<div />}
        placeholder="Say something"
        submitLabel="Post"
        limit={{ unit: 'chars', max: 300 }}
        onSubmit={() => {}}
        mentionTarget={{ channelID: CHANNEL, publishedAt: POSTED }}
        startExpanded
      />,
    )
    const user = userEvent.setup()
    const box = screen.getByPlaceholderText('Say something')
    await user.click(box)
    await user.type(box, '@')
    await waitFor(() => expect(screen.getAllByRole('option')).toHaveLength(3))
    const offered = screen.getAllByRole('option').map((o) => o.textContent)
    expect(offered.join(' ')).not.toMatch(/alice|bob/)
  })

  it('never offers somebody blocked', async () => {
    // A mention is a delivery to whoever it names, and a block is the end of that.
    theirs('public')
    useModerationStore.setState({
      moderation: {
        blocked: { 'did:dht:bob': null },
        mutedPeople: [],
        mutedChannels: [],
      },
    })
    render(
      <Composer
        avatar={<div />}
        placeholder="Say something"
        submitLabel="Post"
        limit={{ unit: 'chars', max: 300 }}
        onSubmit={() => {}}
        mentionTarget={{ channelID: CHANNEL, publishedAt: POSTED }}
        startExpanded
      />,
    )
    const user = userEvent.setup()
    const box = screen.getByPlaceholderText('Say something')
    await user.click(box)
    await user.type(box, '@')
    await waitFor(() => expect(screen.getAllByRole('option')).toHaveLength(1))
    expect(screen.getByRole('option').textContent).toMatch(/alice/)
  })
})
