// The one place everybody muted or blocked is listed, and undone from.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
const calls = vi.hoisted(() => ({
  set: [] as { list: string; id: string; on: boolean }[],
}))
vi.mock('../lib/moderation', () => ({
  setModeration: async (_h: string, list: string, id: string, on: boolean) => {
    calls.set.push({ list, id, on })
    return true
  },
}))

import { MutedAndBlocked } from '../components/MutedAndBlocked'
import type { ChannelManifest } from '../core/types'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const DAVE = 'did:dht:dave'
const BOB = 'did:dht:bob'
const CHANNEL = 'mutedchannel0001'

describe('integration: muted and blocked, on the Curate page', () => {
  beforeEach(() => {
    resetAllStores()
    calls.set.length = 0
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
    )
  })
  afterEach(cleanup)

  it('says when nobody is muted or blocked', () => {
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    render(<MutedAndBlocked onHandleClick={() => {}} />)
    expect(screen.getByText('Nobody muted or blocked.')).toBeInTheDocument()
  })

  it('lists each, and undoes each', async () => {
    useFeedStore.setState({
      manifests: {
        [CHANNEL]: {
          name: 'The loud one',
          items: [],
        } as never as ChannelManifest,
      },
    })
    useModerationStore.setState({
      moderation: {
        blocked: { [DAVE]: null },
        mutedPeople: [BOB],
        mutedChannels: [CHANNEL],
      },
    })
    const user = userEvent.setup()
    render(<MutedAndBlocked onHandleClick={() => {}} />)

    expect(screen.getByText('Blocked')).toBeInTheDocument()
    expect(screen.getByText('Muted people')).toBeInTheDocument()
    expect(
      screen.getByText('The loud one'),
      'a channel by the name it publishes',
    ).toBeInTheDocument()

    const unmutes = screen.getAllByRole('button', { name: 'Unmute' })
    await user.click(unmutes[0])
    await user.click(unmutes[1])
    expect(calls.set).toEqual([
      { list: 'mute-person', id: BOB, on: false },
      { list: 'mute-channel', id: CHANNEL, on: false },
    ])

    await user.click(screen.getByRole('button', { name: 'Unblock' }))
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument())
  })
})
