// Booting with a stored key connects the Sia session, and the connected step is what
// every screen and Curator loop waits on. A key the indexer will not take lands on the
// welcome screen instead.

import { cleanup, render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const sia = vi.hoisted(() => ({
  connected: [] as string[],
  refuse: false,
}))

vi.mock('../lib/sia', () => ({
  connectSia: async (appKeyHex: string) => {
    if (sia.refuse)
      throw new Error('The indexer does not recognize this app key')
    sia.connected.push(appKeyHex)
  },
  downloadItem: async () => new Uint8Array(),
}))
vi.mock('../components/auth/WelcomeScreen', () => ({
  WelcomeScreen: () => null,
}))

import { AuthFlow } from '../components/auth/AuthFlow'
import { useAuthStore } from '../stores/auth'
import { resetAllStores } from './setupFakeApp'

describe('integration: booting with a stored key', () => {
  beforeEach(() => {
    resetAllStores()
    sia.connected.length = 0
    sia.refuse = false
    useAuthStore.setState({
      storedKeyHex: 'ab'.repeat(32),
      indexerURL: 'https://indexer.fake',
    })
  })

  afterEach(cleanup)

  it('connects the session and moves to connected', async () => {
    render(<AuthFlow />)
    await waitFor(() => expect(useAuthStore.getState().step).toBe('connected'))
    expect(sia.connected).toEqual(['ab'.repeat(32)])
  })

  it('lands on the welcome screen when the indexer refuses the key', async () => {
    sia.refuse = true
    render(<AuthFlow />)
    await waitFor(() => expect(useAuthStore.getState().step).toBe('welcome'))
  })
})
