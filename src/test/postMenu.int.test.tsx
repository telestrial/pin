// The ⋯ on a post row: on your own post, edit and delete; on anybody else's, mute and
// block. And none of it opens the post the row opens when clicked.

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
  commands: [] as unknown[],
  set: [] as { list: string; id: string; on: boolean }[],
}))
vi.mock('../lib/api', async () => ({
  ...(await import('./fakeModules')).fakeApiModule(),
  call: async (command: unknown) => {
    calls.commands.push(command)
    return { ok: null }
  },
}))
vi.mock('../lib/moderation', () => ({
  setModeration: async (_h: string, list: string, id: string, on: boolean) => {
    calls.set.push({ list, id, on })
    return true
  },
  readModeration: async () => ({
    blocked: {},
    mutedPeople: [],
    mutedChannels: [],
  }),
  moderationCollections: async () => ['block'],
}))

import { FeedRow } from '../components/FeedRow'
import type { FeedEntry } from '../core/feed'
import { useModerationStore } from '../stores/moderation'
import { usePendingStore } from '../stores/pending'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const MINE = 'minechannel00001'
const THEIRS = 'davechannel00001'
const DAVE = 'did:dht:dave'
const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='
const POSTED = '2026-10-01T00:00:00.000Z'

function entry(channelID: string, name: string, did: string): FeedEntry {
  return {
    item: {
      type: 'text',
      title: '',
      summary: `a post in ${name}`,
      itemURL: 'sia://fake/objects/aa/shared',
      mimeType: 'text/plain',
      byteSize: 1,
      publishedAt: POSTED,
    },
    channel: { authorHandle: '', authorDidDht: did, channelID, name },
  } as FeedEntry
}

function renderRow(e: FeedEntry) {
  const opened = vi.fn()
  const edited = vi.fn()
  render(
    <ul>
      <FeedRow
        entry={e}
        onItemClick={opened}
        onChannelClick={() => {}}
        onHandleClick={() => {}}
        onEditPost={edited}
      />
    </ul>,
  )
  return { opened, edited }
}

const more = () => screen.getByRole('button', { name: 'More' })

describe('integration: the ⋯ on a post', () => {
  beforeEach(() => {
    resetAllStores()
    calls.commands.length = 0
    calls.set.length = 0
    usePendingStore.setState({ commands: [] })
    useModerationStore.setState({
      moderation: { blocked: {}, mutedPeople: [], mutedChannels: [] },
    })
    mountAs(
      createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' }),
      { myChannels: [{ channelID: MINE, channelKey: KEY, name: 'Mine' }] },
    )
  })
  afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
  })

  it('offers edit and delete on your own post, without opening it', async () => {
    const user = userEvent.setup()
    const e = entry(MINE, 'Mine', 'did:dht:me')
    const { opened, edited } = renderRow(e)

    await user.click(more())
    expect(screen.queryByRole('menuitem', { name: /Mute|Block/ })).toBeNull()
    await user.click(screen.getByRole('menuitem', { name: 'Edit post' }))
    expect(edited).toHaveBeenCalledWith(e)
    expect(opened).not.toHaveBeenCalled()
  })

  it('deletes your own post once you confirm', async () => {
    const user = userEvent.setup()
    const { opened } = renderRow(entry(MINE, 'Mine', 'did:dht:me'))
    const prompt = vi.spyOn(window, 'prompt').mockReturnValue('nope')

    await user.click(more())
    await user.click(screen.getByRole('menuitem', { name: 'Delete post' }))
    expect(calls.commands).toEqual([])

    prompt.mockReturnValue('DELETE')
    await user.click(more())
    await user.click(screen.getByRole('menuitem', { name: 'Delete post' }))
    await waitFor(() =>
      expect(calls.commands).toEqual([
        { verb: 'delete-post', channelID: MINE, publishedAt: POSTED },
      ]),
    )
    // Gone from your screens on the press.
    expect(usePendingStore.getState().commands).toMatchObject([
      { verb: 'delete-post', channelID: MINE, publishedAt: POSTED },
    ])
    expect(opened).not.toHaveBeenCalled()
  })

  it('offers no edit on a post that is not text', async () => {
    const user = userEvent.setup()
    const e = entry(MINE, 'Mine', 'did:dht:me')
    renderRow({ ...e, item: { ...e.item, type: 'image' } } as FeedEntry)
    await user.click(more())
    expect(screen.queryByRole('menuitem', { name: 'Edit post' })).toBeNull()
    expect(
      screen.getByRole('menuitem', { name: 'Delete post' }),
    ).toBeInTheDocument()
  })

  it('offers muting and blocking on somebody else’s post', async () => {
    const user = userEvent.setup()
    const { opened } = renderRow(entry(THEIRS, 'Dave’s', DAVE))

    await user.click(more())
    expect(screen.queryByRole('menuitem', { name: 'Delete post' })).toBeNull()
    expect(
      screen.getByRole('menuitem', { name: /^Block @/ }),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('menuitem', { name: 'Mute this channel' }),
    )
    await waitFor(() =>
      expect(calls.set).toEqual([
        { list: 'mute-channel', id: THEIRS, on: true },
      ]),
    )
    expect(opened).not.toHaveBeenCalled()
  })

  it('keeps the block dialog’s clicks off the row', async () => {
    const user = userEvent.setup()
    const { opened } = renderRow(entry(THEIRS, 'Dave’s', DAVE))

    await user.click(more())
    await user.click(screen.getByRole('menuitem', { name: /^Block @/ }))
    const dialog = await screen.findByRole('dialog')
    await user.click(dialog)
    await user.keyboard('{Enter}')
    expect(opened).not.toHaveBeenCalled()
  })
})
