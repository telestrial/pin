// When the mute and block lists are first read.
//
// On desktop the stored key is there the moment the app mounts, before the Curator has
// started, and a read then fails with "Curator is not running". The lists have to be read
// once the Curator can answer, or the menu that offers Block never appears.

import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
const curator = vi.hoisted(() => ({ running: false, reads: 0 }))
vi.mock('../lib/moderation', () => ({
  readModeration: async () => {
    curator.reads++
    if (!curator.running) throw 'Curator is not running'
    return { blocked: {}, mutedPeople: [], mutedChannels: [] }
  },
  moderationCollections: async () => ['block', 'mute-person', 'mute-channel'],
  setModeration: async () => true,
}))

import { ModerationMenu } from '../components/ModerationMenu'
import { useModerationSync } from '../lib/hooks/useModeration'
import { useCuratorStore } from '../stores/curator'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const DAVE = 'did:dht:dave'

function Page() {
  useModerationSync()
  return <ModerationMenu did={DAVE} name="dave" />
}

describe('integration: reading the mute and block lists', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    curator.running = false
    curator.reads = 0
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
    useCuratorStore.setState({ docRestore: 'pending' })
  })
  afterEach(cleanup)

  it('reads the lists once the Curator is up and the doc restored', async () => {
    render(<Page />)
    // The app mounts with the key in hand and the Curator not yet started.
    await new Promise((r) => setTimeout(r, 50))
    expect(screen.queryByRole('button', { name: 'More' })).toBeNull()

    curator.running = true
    act(() => useCuratorStore.setState({ docRestore: 'ready' }))

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'More' })).toBeTruthy(),
    )
  })

  it('reads the lists at once when the Curator is already up', async () => {
    curator.running = true
    useCuratorStore.setState({ docRestore: 'ready' })
    render(<Page />)
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'More' })).toBeTruthy(),
    )
  })
})
