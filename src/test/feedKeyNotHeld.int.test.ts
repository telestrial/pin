// A members-only channel in the feed before this identity holds its key.
//
// Pressing Follow on a Private channel requests access and watches it at once, so the feed
// reads the channel before the author has approved and before any key has been climbed to.
// The object is genuine and only unreadable here, which is waiting, not a failure.

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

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
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import type { SubscriptionRef } from '../core/types'
import { makeCuratorChannelReader } from '../lib/channelLocator'
import { useFeedStore } from '../stores/feed'
import {
  didOfSync,
  fakeDocStore as docStore,
  publishInWorld,
} from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const THEIR_APP_KEY = '33'.repeat(32)
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='

let THEM = ''
let CHANNEL = ''
beforeAll(async () => {
  THEM = didOfSync(THEIR_APP_KEY)
  CHANNEL = await deriveChannelID(channelKeyFromBase64(KEY))
})

describe('integration: a members-only channel whose key is not held yet', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  it('is not a failed read in the feed', async () => {
    const me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me.test',
    })
    publishInWorld(
      THEIR_APP_KEY,
      channelKeyFromBase64(KEY),
      JSON.stringify({
        version: 1,
        name: 'Members',
        description: '',
        authorPubkey: 'ed25519:aa',
        publishedAt: '2026-09-01T00:00:00.000Z',
        visibility: 'private',
        items: [],
      }),
    )
    const sub: SubscriptionRef = {
      authorHandle: '',
      authorDID: '',
      didDht: THEM,
      channelID: CHANNEL,
      channelKey: KEY,
      addedAt: '2026-09-01T00:00:00.000Z',
    }
    mountAs(me, { subscriptions: [sub] })
    const feed = useFeedStore.getState()
    feed.setChannelReader(makeCuratorChannelReader())
    await feed.refresh([sub])
    expect(useFeedStore.getState().errors).toEqual([])
  })
})
