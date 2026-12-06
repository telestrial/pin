// Who can read a Secret channel you own, and inviting and removing them.
//
// The roster and the invitation are the Curator's — the `invite` command seals an
// invitation to the encryption key the person's directory publishes and seats them in the
// member tree, in Rust (`pin_curator::api`, tested there) — so what this covers is the
// seam: the button appears on your own Secret channel and nowhere else, the list is the
// roster read's standing seatings, a pick sends the command, and a person with no key is
// told why.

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

// The fake's reads, and the two seating commands answered as the Curator would: seated, or
// — for somebody with no key — refused with the Curator's not-found.
const sent = vi.hoisted(() => [] as unknown[])
vi.mock('../lib/api', async () => {
  const fake = (await import('./fakeModules')).fakeApiModule()
  return {
    ...fake,
    call: async (command: { verb: string; did?: string }, id?: string) => {
      if (command.verb === 'invite' || command.verb === 'remove-member') {
        sent.push(command)
        if (command.verb === 'invite' && command.did === 'did:dht:bob')
          return {
            error: {
              kind: 'not-found',
              message: 'did:dht:bob publishes no encryption key',
            },
          }
        return { ok: command.verb === 'invite' ? {} : 1 }
      }
      return fake.call(command as never, id)
    },
  }
})

import {
  directory_collection,
  members_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ChannelView } from '../components/channel/ChannelView'
import type { ChannelManifest, ChannelVisibility } from '../core/types'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const ME = 'did:dht:me'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const CHANNEL = 'mysecretchannel1'
const ALICE = 'did:dht:alice'
const BOB = 'did:dht:bob'
const ENC = 'ZW5jcnlwdGlvbi1rZXktb2YtYWxpY2UtMzItYnl0ZXM='

const put = (key: string, value: unknown) =>
  docStore.set(key, new TextEncoder().encode(JSON.stringify(value)))

/** A directory record as the crawl writes one, with or without an encryption key. */
function hold(didDht: string, username: string, encKey?: string) {
  put(`${directory_collection()}/${didDht}`, {
    profile: { username, displayName: username },
    channels: [],
    reach: [],
    follows: [],
    handleFollows: [],
    ...(encKey ? { encKey } : {}),
    url: 'sia://held',
    epoch: 1,
    seenAt: '2026-09-01T12:00:00.000Z',
  })
}

function seat(id: string, did: string, removedAt?: string) {
  put(`${members_collection()}/${CHANNEL}:${id}`, {
    id,
    did,
    encKey: ENC,
    leaf: 0,
    addedAt: '2026-10-01T00:00:00.000Z',
    ...(removedAt ? { removedAt } : {}),
  })
}

function owning(visibility: ChannelVisibility) {
  useAuthStore.setState({
    myDidDht: ME,
    myChannels: [
      {
        channelID: CHANNEL,
        channelKey: KEY,
        name: 'Hidden room',
        createdAt: '2026-09-01T00:00:00.000Z',
        visibility,
      },
    ],
    subscriptions: [
      {
        authorHandle: '',
        authorDID: '',
        didDht: ME,
        channelID: CHANNEL,
        channelKey: KEY,
        addedAt: '2026-09-01T00:00:00.000Z',
      },
    ],
  })
  useFeedStore.setState({
    manifests: {
      [CHANNEL]: {
        version: 1,
        name: 'Hidden room',
        description: '',
        authorPubkey: 'ed25519:aa',
        authorDidDht: ME,
        publishedAt: '2026-09-01T00:00:00.000Z',
        visibility,
        items: [],
      } as ChannelManifest,
    },
  })
}

function view() {
  return render(
    <ChannelView
      authorHandle=""
      channelID={CHANNEL}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onEdit={() => {}}
      onUnpin={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
}

async function openMembers() {
  view()
  await userEvent.click(await screen.findByRole('button', { name: 'Members' }))
  return screen.findByRole('region', { name: 'Members' })
}

describe('integration: the members of a Secret channel you own', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    sent.length = 0
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('offers Members on a Secret channel and not on a public one', async () => {
    owning('public')
    view()
    await screen.findByRole('button', { name: 'More' })
    expect(screen.queryByRole('button', { name: 'Members' })).toBeNull()
  })

  it('offers Members on a private channel too', async () => {
    owning('private')
    view()
    expect(
      await screen.findByRole('button', { name: 'Members' }),
    ).toBeInTheDocument()
  })

  it('lists the standing members, leaving a removed seating out', async () => {
    hold(ALICE, 'alice', ENC)
    hold(BOB, 'bob', ENC)
    seat('s1', ALICE)
    seat('s2', BOB, '2026-10-01T01:00:00.000Z')
    owning('secret')

    const panel = await openMembers()

    await waitFor(() => expect(panel).toHaveTextContent('@alice'))
    expect(panel).not.toHaveTextContent('@bob')
  })

  it('invites a person with the key their directory publishes', async () => {
    hold(ALICE, 'alice', ENC)
    owning('secret')
    const panel = await openMembers()

    await userEvent.type(screen.getByRole('searchbox'), 'alice')
    await userEvent.click(await screen.findByRole('button', { name: '@alice' }))

    await waitFor(() =>
      expect(sent).toEqual([
        { verb: 'invite', channelID: CHANNEL, did: ALICE },
      ]),
    )
    expect(panel).toBeInTheDocument()
  })

  it('says why somebody with no encryption key cannot be invited', async () => {
    hold(BOB, 'bob')
    owning('secret')
    await openMembers()

    await userEvent.type(screen.getByRole('searchbox'), 'bob')
    await userEvent.click(await screen.findByRole('button', { name: '@bob' }))

    await screen.findByText(/haven’t published an encryption key/)
  })

  it('removes a member from the roster', async () => {
    hold(ALICE, 'alice', ENC)
    seat('s1', ALICE)
    owning('secret')
    await openMembers()

    await userEvent.click(await screen.findByRole('button', { name: 'Remove' }))

    await waitFor(() =>
      expect(sent).toEqual([
        { verb: 'remove-member', channelID: CHANNEL, did: ALICE },
      ]),
    )
  })
})
