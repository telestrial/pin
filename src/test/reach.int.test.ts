// The reach ladder: what the crawl already holds is preferred over resolving somebody
// again.
//
// `makeReach` backs the walk in `core/network` — the reachable-people count runs through
// it. It has two rungs, and the thing worth
// locking is the ORDER, which is invisible to a test that only stocks one of them: with
// only the network stocked, a broken index still passes. So every case here stocks the two
// rungs with DIFFERENT answers and asserts which one came back.

import { waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/visit', async () =>
  (await import('./fakeModules')).fakeVisitModule(),
)

import { directory_collection } from '../../crates/pin-core/pkg/pin_core.js'
import { DIRECTORY_DOC_VERSION } from '../core/identityDoc'
import { makeReach } from '../lib/reach'
import {
  fakeDocStore as docStore,
  publishFakeDirectory,
  unpublishFakeDirectory,
} from './fakeModules'
import {
  createFakeApp,
  FAKE_APP_KEY_HEX,
  type FakeAccount,
  resetAllStores,
} from './setupFakeApp'

const THEM = 'did:dht:them'
const HELD_FOLLOW = 'did:dht:heldfollow'
const NETWORK_FOLLOW = 'did:dht:networkfollow'

/** The crawl's record of somebody, as the doc holds it. */
function heldRecord(didDht: string): {
  tier: string
  profile?: { username?: string } | null
  follows: { didDht: string }[]
} | null {
  const bytes = docStore.get(`${directory_collection()}/${didDht}`)
  return bytes ? JSON.parse(new TextDecoder().decode(bytes)) : null
}

/** What the crawl recorded about them, at the tier it still holds them. */
function hold(
  didDht: string,
  username: string,
  follows: string[],
  tier = 'full',
) {
  docStore.set(
    `${directory_collection()}/${didDht}`,
    new TextEncoder().encode(
      JSON.stringify({
        tier,
        profile: tier === 'full' ? { username } : null,
        channels: [],
        reach: [],
        follows:
          tier === 'minimal'
            ? []
            : follows.map((f) => ({ didDht: f, channelID: 'c1' })),
        handleFollows: [],
        url: 'sia://held',
        epoch: 1,
        seenAt: '2026-09-01T12:00:00.000Z',
      }),
    ),
  )
}

/** What they currently publish about themselves, over pkarr and Sia. */
async function publish(didDht: string, username: string, follows: string[]) {
  await publishFakeDirectory(didDht, {
    version: DIRECTORY_DOC_VERSION,
    profile: { username },
    channels: [],
    follows: follows.map((f) => ({ didDht: f, channelID: 'c1' })),
    handleFollows: [],
    updatedAt: new Date().toISOString(),
  })
}

describe('the reach ladder', () => {
  let me: FakeAccount

  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me.test',
    })
  })

  it('answers from what the crawl holds rather than resolving again', async () => {
    // Both rungs stocked, disagreeing. The network copy is the one that must NOT win —
    // it costs a DHT lookup and a Sia download to learn what is already in the doc.
    hold(THEM, 'from-the-index', [HELD_FOLLOW])
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([HELD_FOLLOW])
  })

  it('resolves anyone the crawl has not reached', async () => {
    // The frontier case, and the reason the second rung stays: an identity nobody has
    // crawled is the ordinary state, not a failure.
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([NETWORK_FOLLOW])
  })

  it('skips the index entirely when given no key', async () => {
    // How the socialGraph harness drives the walk, and how any caller with no open doc
    // does. A held record must not leak into a build that did not ask for one.
    hold(THEM, 'from-the-index', [HELD_FOLLOW])
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client)

    expect(await fetch(THEM)).toEqual([NETWORK_FOLLOW])
  })

  it('keeps answering for a held identity whose record is off the DHT', async () => {
    // Relay lag and propagation gaps are routine on the browser tier, and this is the
    // rung that makes them survivable: what we hold answers without asking anyone.
    hold(THEM, 'from-the-index', [HELD_FOLLOW])
    unpublishFakeDirectory(THEM)

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([HELD_FOLLOW])
  })

  it('records anyone it had to read', async () => {
    // A walk that went to the network would go again next session unless what it read
    // was kept, so the read is recorded as it is made.
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)
    await fetch(THEM)

    await waitFor(() =>
      expect(heldRecord(THEM)?.follows.map((f) => f.didDht)).toEqual([
        NETWORK_FOLLOW,
      ]),
    )
  })

  it('walks through a reduced record on the edges it still carries', async () => {
    // The reduced tier exists so distance keeps propagating and the horizon fades rather
    // than cutting. Its profile is gone, but its edges are real and cost nothing.
    hold(THEM, '', [HELD_FOLLOW], 'reduced')
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([HELD_FOLLOW])
  })

  it('resolves a minimal record rather than reading it as nobody to walk to', async () => {
    // A minimal record kept the way back to them and nothing else, so its empty follows
    // are what the crawl dropped rather than what they publish. Reading that as an answer
    // stops a walk AT them instead of THROUGH them, and every branch behind them goes
    // missing — deny-by-absence, in the shape of the sweep that once near-wiped an account.
    hold(THEM, '', [], 'minimal')
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([NETWORK_FOLLOW])
  })

  it('records nobody whose record the crawl faded on purpose', async () => {
    // A record fades because the crawl decided this person is past the horizon. A
    // transitive hop in a walk is not somebody looking at them, so recording them would
    // put them back in full only to fade them again, on every walk, forever. A screen that
    // actually renders them records them.
    hold(THEM, '', [], 'minimal')
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)
    await fetch(THEM)
    await new Promise((r) => setTimeout(r, 10))

    expect(heldRecord(THEM)?.tier).toBe('minimal')
  })

  it('reads nobody it could answer from what is held', async () => {
    // A read spends a lookup, and a held identity already answered the walk.
    hold(THEM, 'from-the-index', [HELD_FOLLOW])
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)
    await fetch(THEM)
    await new Promise((r) => setTimeout(r, 10))

    expect(heldRecord(THEM)?.profile?.username).toBe('from-the-index')
  })

  it('writes once however many times the same person is looked at', async () => {
    // Every write to this doc is announced to every syncing instance AND a reason to
    // mirror the whole doc to Sia. A feed re-rendering the same person must not cost a
    // write per render — that is the shape of the churn bug of 2026-08-29, which
    // re-uploaded an idle account's entire doc every seventeen seconds.
    await publish(THEM, 'from-the-network', [NETWORK_FOLLOW])

    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)
    await fetch(THEM)
    await waitFor(() => expect(heldRecord(THEM)).not.toBeNull())
    const first = docStore.get(`${directory_collection()}/${THEM}`)

    // A fresh build, so the per-build memo does not answer instead of the doc.
    await makeReach(me.client, FAKE_APP_KEY_HEX).fetch(THEM)
    await new Promise((r) => setTimeout(r, 10))

    expect(docStore.get(`${directory_collection()}/${THEM}`)).toBe(first)
  })

  it('walks on from an identity it can reach on neither rung', async () => {
    // Nobody to walk to is an answer rather than a failure, so the walk carries on.
    const { fetch } = makeReach(me.client, FAKE_APP_KEY_HEX)

    expect(await fetch(THEM)).toEqual([])
  })
})
