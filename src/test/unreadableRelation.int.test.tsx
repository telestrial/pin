// A relation to a channel that can no longer be read.
//
// A channel's author can retract it, and a locator can stop resolving. Either way the page
// has no manifest, and the relation controls used to render only beside one — so a channel
// you watched or followed stayed in your list with no way to drop it. Dropping needs only
// the relation you hold, so it stays available; starting one still needs the channel.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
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
vi.mock('../lib/visit', async () =>
  (await import('./fakeModules')).fakeVisitModule(),
)

import { ChannelView } from '../components/channel/ChannelView'
import { channelKeyFromBase64, deriveChannelID } from '../core/crypto'
import { command } from '../lib/api'
import { useAuthStore } from '../stores/auth'
import { fakeDocStore as docStore } from './fakeModules'
import type { FakeAccount } from './setupFakeApp'
import {
  createFakeApp,
  mountAs,
  resetAllStores,
  settingsFromCurator,
} from './setupFakeApp'

const AUTHOR = 'did:dht:gone'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
let CHANNEL = ''
let me: FakeAccount
let stop: () => void = () => {}

/** Watching a channel nothing publishes any more: no manifest anywhere. */
async function watching() {
  stop = await settingsFromCurator(me)
  await command({ verb: 'watch', author: AUTHOR, channelKey: KEY })
  await waitFor(() =>
    expect(useAuthStore.getState().subscriptions).toHaveLength(1),
  )
}

function view() {
  return render(
    <ChannelView
      authorHandle=""
      channelID={CHANNEL}
      onItemClick={() => {}}
      onChannelClick={() => {}}
      onHandleClick={() => {}}
      onBack={() => {}}
      sidebar={null}
      rightSidebar={null}
    />,
  )
}

describe('integration: a relation to a channel that cannot be read', () => {
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
    CHANNEL = await deriveChannelID(channelKeyFromBase64(KEY))
  })
  afterEach(() => {
    stop()
    cleanup()
  })

  it('can still be unwatched', async () => {
    await watching()
    view()

    await userEvent.click(
      await screen.findByRole('button', { name: 'Watching' }),
    )

    await waitFor(() =>
      expect(useAuthStore.getState().subscriptions).toEqual([]),
    )
  })

  it('can still be unfollowed, leaving a watch made on its own', async () => {
    await watching()
    await command({
      verb: 'follow-channel',
      author: AUTHOR,
      channelID: CHANNEL,
    })
    await waitFor(() => expect(useAuthStore.getState().follows).toHaveLength(1))
    view()

    await userEvent.click(
      await screen.findByRole('button', { name: 'Following' }),
    )

    await waitFor(() => expect(useAuthStore.getState().follows).toEqual([]))
    // A follow no longer brings a watch with it, so dropping one takes no watch away.
    expect(useAuthStore.getState().subscriptions).toHaveLength(1)
  })
})
