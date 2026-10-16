// Integration test: what a mute or a block does to the home feed.
//
// Enters at the feed store, since the collation is not what is under test here: the home
// feed's own filter and the row's placeholder are. A muted voice's own post is gone; somebody
// else circulating it leaves a placeholder that a mute lets you open and a block does not.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)

import { FeedRow, HomeFeed } from '../components/HomeFeed'
import type { FeedEntry } from '../core/feed'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const ALICE = 'did:dht:alice'
const BOB = 'did:dht:bob'
const CAROL = 'did:dht:carol'
const DAVE = 'did:dht:dave'

function post(
  author: string,
  channelID: string,
  text: string,
  at: string,
): FeedEntry {
  return {
    item: {
      id: text,
      itemURL: `sia://${text}`,
      type: 'text',
      title: '',
      summary: text,
      publishedAt: at,
      mimeType: 'text/markdown',
      byteSize: text.length,
    },
    channel: {
      authorHandle: '',
      authorDidDht: author,
      channelID,
      name: `channel ${channelID}`,
    },
  }
}

function circulated(original: FeedEntry, at: string): FeedEntry {
  return {
    ...original,
    repost: {
      channel: {
        authorHandle: '',
        authorDidDht: CAROL,
        channelID: 'carolchannel0001',
        name: "Carol's",
      },
      at,
    },
  }
}

describe('integration: mutes and blocks in the home feed', () => {
  beforeEach(() => resetAllStores())
  afterEach(cleanup)

  it("hides a muted voice and stands placeholders in for others' reposts of it", async () => {
    const app = createFakeApp()
    mountAs(app.createAccount({ did: 'did:plc:john', handle: 'john.test' }))

    const alices = post(
      ALICE,
      'alicechannel0001',
      'alice wrote this',
      '2026-10-01T01:00:00.000Z',
    )
    const daves = post(
      DAVE,
      'davechannel00001',
      'dave wrote this',
      '2026-10-01T02:00:00.000Z',
    )
    useFeedStore.setState({
      entries: [
        alices,
        post(
          BOB,
          'bobchannel000001',
          'bob wrote this',
          '2026-10-01T03:00:00.000Z',
        ),
        circulated(alices, '2026-10-01T04:00:00.000Z'),
        circulated(daves, '2026-10-01T05:00:00.000Z'),
      ],
      lastRefreshedAt: '2026-10-01T06:00:00.000Z',
    })
    useModerationStore.setState({
      moderation: {
        blocked: { [DAVE]: '2026-10-01T00:00:00.000Z' },
        mutedPeople: [ALICE],
        mutedChannels: [],
      },
    })

    render(
      <HomeFeed
        onItemClick={() => {}}
        onChannelClick={() => {}}
        onHandleClick={() => {}}
      />,
    )

    await waitFor(() =>
      expect(screen.getByText('bob wrote this')).toBeInTheDocument(),
    )
    expect(
      screen.queryByText('alice wrote this'),
      "alice's own post and carol's repost of it are both withheld",
    ).toBeNull()
    expect(screen.queryByText('dave wrote this')).toBeNull()
    expect(screen.getByText('From someone you muted')).toBeInTheDocument()
    expect(screen.getByText('From someone you blocked')).toBeInTheDocument()
    expect(
      screen.getAllByText('Reposted by').length,
      'both placeholders still say who circulated them',
    ).toBe(2)

    // One Show, on the mute: a block offers none.
    const show = screen.getAllByRole('button', { name: 'Show' })
    expect(show).toHaveLength(1)
    await userEvent.click(show[0])
    expect(
      screen.getAllByText('alice wrote this'),
      'only the repost opens; her own post stays out of the feed',
    ).toHaveLength(1)
    expect(screen.queryByText('dave wrote this')).toBeNull()
  })

  it('offers no gestures on something by a blocked person, shown where it was opened', async () => {
    // A channel page still shows that voice's own posts. Nothing on them can be liked, kept
    // or circulated: a block is the end of engaging with them.
    const app = createFakeApp()
    mountAs(app.createAccount({ did: 'did:plc:john', handle: 'john.test' }))
    useModerationStore.setState({
      moderation: {
        blocked: { [DAVE]: '2026-10-01T00:00:00.000Z' },
        mutedPeople: [],
        mutedChannels: [],
      },
    })
    const row = (author: string, text: string) => (
      <ul>
        <FeedRow
          entry={post(
            author,
            `0000000000`.slice(0, 16),
            text,
            '2026-10-01T01:00:00.000Z',
          )}
          onItemClick={() => {}}
          onChannelClick={() => {}}
          onHandleClick={() => {}}
        />
      </ul>
    )
    render(
      <>
        {row(BOB, 'bob wrote this')}
        {row(DAVE, 'dave wrote this')}
      </>,
    )
    await waitFor(() =>
      expect(screen.getByText('dave wrote this')).toBeInTheDocument(),
    )
    expect(
      screen.getAllByRole('button', { name: 'Like' }),
      "bob's post offers one; dave's none",
    ).toHaveLength(1)
  })
})
