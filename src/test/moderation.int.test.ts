// Muting from the screen's side: `lib/moderation` sends the mute commands and reads the
// lists through the Curator's API, which this tier's fake plans and answers with the same
// Rust rules (`pin_curator::api`).

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import {
  moderationCollections,
  readModeration,
  setModeration,
} from '../lib/moderation'
import { fakeDocStore as docStore } from './fakeModules'
import {
  createFakeApp,
  type FakeAccount,
  mountAs,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const DAVE = `did:dht:${'d'.repeat(52)}`
const CHANNEL = 'chanchanchanchan'

describe('integration: muting through the Curator', () => {
  let me: FakeAccount
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
  })

  it('mutes and unmutes a person and a channel, and reads the lists back', async () => {
    await restoredAs(me)
    await setModeration(me.appKeyHex, 'mute-person', DAVE, true)
    await setModeration(me.appKeyHex, 'mute-channel', CHANNEL, true)
    expect(await readModeration(me.appKeyHex)).toEqual({
      blocked: {},
      mutedPeople: [DAVE],
      mutedChannels: [CHANNEL],
    })

    await setModeration(me.appKeyHex, 'mute-person', DAVE, false)
    await setModeration(me.appKeyHex, 'mute-channel', CHANNEL, false)
    expect(await readModeration(me.appKeyHex)).toEqual({
      blocked: {},
      mutedPeople: [],
      mutedChannels: [],
    })
  })

  it('reads the lists before the restore, and mutes only after it', async () => {
    // Nothing a read answers here depends on settings; a mute is a command, and commands
    // wait for the doc to be put back.
    expect(await readModeration(me.appKeyHex)).toEqual({
      blocked: {},
      mutedPeople: [],
      mutedChannels: [],
    })
    await expect(
      setModeration(me.appKeyHex, 'mute-person', DAVE, true),
    ).rejects.toThrow(/settings/)
  })

  it('refuses what is not a person or a channel, and a block as a mute', async () => {
    await restoredAs(me)
    await expect(
      setModeration(me.appKeyHex, 'mute-person', 'dave', true),
    ).rejects.toThrow()
    await expect(
      setModeration(me.appKeyHex, 'block' as 'mute-person', DAVE, true),
    ).rejects.toThrow(/not a list a mute is put on/)
  })

  it('names the collections the lists live in', async () => {
    expect((await moderationCollections()).sort()).toEqual(
      ['block', 'mute-channel', 'mute-person'].sort(),
    )
  })
})
