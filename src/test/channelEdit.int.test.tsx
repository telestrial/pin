// Saving a channel's settings, as the form sees it.
//
// A picked image is staged on this device and the command names it; the command carries
// only what changed. The Curator uploads the images, commits the edited manifest after any
// earlier edit of the same channel, renames the owned record and frees the images the edit
// replaces (`pin_curator::pending`, tested there). What this tier owns is the screen's half.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { EditChannel } from '../components/channel/EditChannel'
import type { ChannelManifest } from '../core/types'
import { useFeedStore } from '../stores/feed'
import {
  fakeDocStore as docStore,
  FAKE_STAGING_DEVICE,
  fakeStaged,
} from './fakeModules'
import {
  createFakeApp,
  mountAs,
  pendingWork,
  recordOwnChannel,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8='

async function editingAChannel() {
  const me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me' })
  mountAs(me)
  await restoredAs(me)
  const channelID = await recordOwnChannel(me, {
    channelKey: KEY,
    name: 'A channel',
  })
  useFeedStore.getState().setManifest(channelID, {
    version: 1,
    name: 'A channel',
    description: 'about things',
    authorPubkey: 'ed25519:aa',
    publishedAt: '2026-11-01T00:00:00.000Z',
    visibility: 'public',
    comments: true,
    cover: {
      itemURL: 'sia://host/objects/old-cover/shared#encryption_key=c',
      mimeType: 'image/png',
    },
    items: [],
  } as ChannelManifest)
  const onSaved = vi.fn()
  render(
    <EditChannel
      channelID={channelID}
      channelKey={KEY}
      onCancel={() => {}}
      onSaved={onSaved}
    />,
  )
  await screen.findByDisplayValue('A channel')
  return { channelID, onSaved }
}

describe('integration: saving a channel', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    fakeStaged.clear()
  })
  afterEach(cleanup)

  it('sends only what changed, with a picked avatar staged and the cover removed', async () => {
    const user = userEvent.setup()
    const { channelID, onSaved } = await editingAChannel()
    const name = screen.getByDisplayValue('A channel')
    await user.clear(name)
    await user.type(name, 'Renamed')
    await user.click(screen.getByRole('checkbox', { name: /Take comments/ }))
    const [avatarInput] = Array.from(
      document.querySelectorAll<HTMLInputElement>('input[type="file"]'),
    )
    await user.upload(
      avatarInput,
      new File(['a face'], 'face.webp', { type: 'image/webp' }),
    )
    await user.click(screen.getByRole('button', { name: 'Remove cover' }))
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    const edits = pendingWork().filter((w) => w.verb === 'edit-channel')
    expect(edits).toHaveLength(1)
    const edit = edits[0] as Record<string, unknown> & {
      avatar: { set: { stagedID: string; mimeType: string } }
    }
    expect(edit.channelID).toBe(channelID)
    expect(edit.name).toBe('Renamed')
    expect(edit.comments).toBe(false)
    expect(edit.cover).toBe('remove')
    expect('description' in edit).toBe(false)
    expect(edit.device).toBe(FAKE_STAGING_DEVICE)
    expect(edit.avatar.set.mimeType).toBe('image/webp')
    expect(
      new TextDecoder().decode(fakeStaged.get(edit.avatar.set.stagedID)),
    ).toBe('a face')
  })

  it('sends nothing when nothing changed', async () => {
    const user = userEvent.setup()
    const { onSaved } = await editingAChannel()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    expect(pendingWork()).toHaveLength(0)
  })
})
