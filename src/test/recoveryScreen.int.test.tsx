// The recovery screen and a returning Sia account.
//
// Registering a phrase that is not the existing Pin account's makes a new, empty
// identity, and the SDK does it without complaint. So for a returning account the screen
// checks the phrase first and goes ahead on a mismatch only when told to — and a check
// that cannot run stops the screen rather than waving the phrase through.

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { sia } = vi.hoisted(() => ({
  sia: {
    returning: false as boolean | Error,
    matches: true as boolean | Error,
    registered: [] as string[],
    checked: [] as string[],
  },
}))

const answer = <T,>(v: T | Error): Promise<T> =>
  v instanceof Error ? Promise.reject(v) : Promise.resolve(v)

vi.mock('../lib/siaAuth', () => ({
  siaAccountIsReturning: () => answer(sia.returning),
  phraseMatchesExistingAccount: (m: string) => {
    sia.checked.push(m)
    return answer(sia.matches)
  },
  registerSiaAccount: async (m: string) => {
    sia.registered.push(m)
    return 'a1'.repeat(32)
  },
  generateRecoveryPhrase: async () => 'fresh words for a brand new account',
  validateRecoveryPhrase: async () => {},
}))

vi.mock('../lib/connectSiaClient', () => ({
  connectSiaClient: async () => ({}),
}))

import { RecoveryScreen } from '../components/auth/RecoveryScreen'
import { useAuthStore } from '../stores/auth'

const PHRASE = 'the twelve words of the existing account typed in by hand'

function typePhrase(value: string) {
  fireEvent.change(screen.getByPlaceholderText(/word word word/), {
    target: { value },
  })
}

describe('integration: the recovery screen with a returning Sia account', () => {
  beforeEach(() => {
    sia.returning = false
    sia.matches = true
    sia.registered = []
    sia.checked = []
    useAuthStore.setState({ setClient: () => {} } as never)
  })

  afterEach(() => {
    cleanup()
  })

  it('opens on the phrase field for an account that already exists', async () => {
    sia.returning = true
    render(<RecoveryScreen />)

    expect(
      await screen.findByText(/already has a Pin account\. Enter its/),
    ).toBeTruthy()
    expect(screen.getByText('Welcome back')).toBeTruthy()
  })

  it('registers the existing account phrase without a warning', async () => {
    sia.returning = true
    sia.matches = true
    render(<RecoveryScreen />)
    await screen.findByText('Welcome back')

    typePhrase(PHRASE)
    fireEvent.click(screen.getByText('Restore my account'))

    await waitFor(() => expect(sia.registered).toEqual([PHRASE]))
    expect(sia.checked).toEqual([PHRASE])
  })

  it('stops on a phrase that is not the existing account and goes on only when told', async () => {
    sia.returning = true
    sia.matches = false
    render(<RecoveryScreen />)
    await screen.findByText('Welcome back')

    typePhrase(PHRASE)
    fireEvent.click(screen.getByText('Restore my account'))

    expect(
      await screen.findByText(/creates a new, separate identity/),
    ).toBeTruthy()
    expect(sia.registered).toEqual([])

    fireEvent.click(screen.getByText('Create a new identity anyway'))
    await waitFor(() => expect(sia.registered).toEqual([PHRASE]))
  })

  it('stops a new phrase made for an account that already exists', async () => {
    sia.returning = true
    sia.matches = false
    render(<RecoveryScreen />)
    await screen.findByText('Welcome back')

    fireEvent.click(screen.getByText('Back'))
    fireEvent.click(screen.getByText('Create a new account'))
    fireEvent.click(await screen.findByText("I've saved it — continue"))

    expect(
      await screen.findByText(/these words are not its recovery phrase/),
    ).toBeTruthy()
    expect(sia.registered).toEqual([])
  })

  it('does not check a phrase for an account that has no Pin account yet', async () => {
    sia.returning = false
    render(<RecoveryScreen />)

    fireEvent.click(await screen.findByText('Create a new account'))
    fireEvent.click(await screen.findByText("I've saved it — continue"))

    await waitFor(() =>
      expect(sia.registered).toEqual(['fresh words for a brand new account']),
    )
    expect(sia.checked).toEqual([])
  })

  it('registers nothing when the check cannot run', async () => {
    sia.returning = true
    sia.matches = new Error('indexer unreachable')
    render(<RecoveryScreen />)
    await screen.findByText('Welcome back')

    typePhrase(PHRASE)
    fireEvent.click(screen.getByText('Restore my account'))

    expect(await screen.findByText(/Couldn't check this phrase/)).toBeTruthy()
    expect(sia.registered).toEqual([])
  })
})
