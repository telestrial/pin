// Muting and blocking from the menu a profile and a channel page carry.
//
// What a block asks first is the part worth locking: the channels it can act on, ticked by
// default and untickable one by one, and what reaches the queued action as a result. And
// what lifting it offers back rather than doing.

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
  invited: [] as { channelKey: string; did: string }[],
}))
vi.mock('../lib/moderation', () => ({
  setModeration: async (_h: string, list: string, id: string, on: boolean) => {
    calls.set.push({ list, id, on })
    return true
  },
}))
vi.mock('../lib/members', async (orig) => ({
  ...(await orig<typeof import('../lib/members')>()),
  readRoster: async (channelID: string) =>
    channelID === MINE
      ? [{ id: 's', did: DAVE, encKey: 'k', leaf: 0, addedAt: POSTED }]
      : [],
}))
vi.mock('../lib/invite', async (orig) => ({
  ...(await orig<typeof import('../lib/invite')>()),
  invitePerson: async (_h: string, channelKey: string, did: string) => {
    calls.invited.push({ channelKey, did })
    return {}
  },
}))

import { ModerationMenu } from '../components/ModerationMenu'
import type { ChannelManifest } from '../core/types'
import { useActionStore } from '../stores/actionQueue'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { fakeDocStore as docStore } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const DAVE = 'did:dht:dave'
const MINE = 'minechannel00001'
const OTHER = 'otherchannel0001'
const THEIRS = 'davechannel00001'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const POSTED = '2026-10-01T00:00:00.000Z'
const NONE = { blocked: {}, mutedPeople: [], mutedChannels: [] }

describe('integration: the mute and block menu', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    calls.set.length = 0
    calls.invited.length = 0
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
      {
        myChannels: [
          { channelID: MINE, channelKey: KEY, name: 'Mine' },
          { channelID: OTHER, channelKey: KEY, name: 'Other' },
        ],
        subscriptions: [
          {
            authorHandle: '',
            didDht: DAVE,
            channelID: THEIRS,
            channelKey: KEY,
            addedAt: POSTED,
          } as never,
        ],
      },
    )
    useAuthStore.setState((s) => ({
      myChannels: s.myChannels.map((c) => ({
        ...c,
        visibility: 'private' as const,
      })),
    }))
    useFeedStore.setState({
      manifests: {
        [THEIRS]: {
          version: 1,
          name: 'Dave’s',
          description: '',
          authorPubkey: 'ed25519:aa',
          authorDidDht: DAVE,
          publishedAt: POSTED,
          visibility: 'secret',
          items: [],
        } as ChannelManifest,
      },
    })
  })
  afterEach(cleanup)

  it('offers nothing until the lists are read', () => {
    render(<ModerationMenu did={DAVE} name="dave" />)
    expect(screen.queryByRole('button', { name: 'More' })).toBeNull()
  })

  it('mutes a channel and a person with a toggle', async () => {
    useModerationStore.setState({ moderation: NONE })
    const user = userEvent.setup()
    render(
      <ModerationMenu
        did={DAVE}
        name="dave"
        channel={{ channelID: THEIRS, name: 'Dave’s' }}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'More' }))
    await user.click(
      screen.getByRole('menuitem', { name: 'Mute this channel' }),
    )
    await user.click(screen.getByRole('button', { name: 'More' }))
    await user.click(screen.getByRole('menuitem', { name: 'Mute @dave' }))
    expect(calls.set).toEqual([
      { list: 'mute-channel', id: THEIRS, on: true },
      { list: 'mute-person', id: DAVE, on: true },
    ])
  })

  it('asks which channels a block acts on, and queues what was ticked', async () => {
    useModerationStore.setState({ moderation: NONE })
    const user = userEvent.setup()
    render(<ModerationMenu did={DAVE} name="dave" />)
    await user.click(screen.getByRole('button', { name: 'More' }))
    await user.click(screen.getByRole('menuitem', { name: 'Block @dave' }))

    // Only the channel he holds a seat in, and his channel this identity reads.
    const mine = await screen.findByRole('checkbox', { name: 'Mine' })
    const theirs = screen.getByRole('checkbox', { name: 'Dave’s' })
    expect(screen.queryByRole('checkbox', { name: 'Other' })).toBeNull()
    expect([mine, theirs].map((c) => (c as HTMLInputElement).checked)).toEqual([
      true,
      true,
    ])

    await user.click(theirs)
    await user.click(screen.getByRole('button', { name: 'Block' }))
    await waitFor(() =>
      expect(useActionStore.getState().actions).toHaveLength(1),
    )
    const action = useActionStore.getState().actions[0]
    expect(action.kind).toBe('block')
    if (action.kind !== 'block') return
    expect(action.intent.did).toBe(DAVE)
    expect(action.intent.undo.members).toEqual([MINE])
    expect(action.intent.undo.left, 'unticked, so not left').toEqual([])
  })

  it('lifts a block and offers back what it could not simply undo', async () => {
    useModerationStore.setState({
      moderation: {
        ...NONE,
        blocked: {
          [DAVE]: {
            at: POSTED,
            undo: {
              person: true,
              follows: [],
              likes: [],
              reposts: [],
              members: [MINE],
              left: [
                {
                  channelID: THEIRS,
                  channelKey: KEY,
                  didDht: DAVE,
                  name: 'Dave’s',
                },
              ],
            },
          },
        },
      },
    })
    const user = userEvent.setup()
    render(<ModerationMenu did={DAVE} name="dave" />)
    await user.click(screen.getByRole('button', { name: 'More' }))
    expect(
      screen.queryByRole('menuitem', { name: 'Mute @dave' }),
      'a block already hides everything a mute would',
    ).toBeNull()
    await user.click(screen.getByRole('menuitem', { name: 'Unblock @dave' }))
    await user.click(screen.getByRole('button', { name: 'Unblock' }))

    const action = useActionStore.getState().actions[0]
    expect(action?.kind).toBe('unblock')
    expect(await screen.findByText('Mine')).toBeInTheDocument()
    expect(screen.getByText('Dave’s')).toBeInTheDocument()
    expect(calls.invited, 'offered, never done').toEqual([])
    await user.click(screen.getByRole('button', { name: 'Invite back' }))
    await waitFor(() =>
      expect(calls.invited).toEqual([{ channelKey: KEY, did: DAVE }]),
    )
  })
})
