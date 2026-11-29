// Creating a channel, as the form sees it.
//
// The form stages the picked images on this device and sends one command; the Curator
// mints the channel's key, uploads the images, commits the manifest and records the
// channel as owned (`pin_curator::pending`, tested there). What this tier owns is the
// screen's half — what the command says for what was filled in and picked.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { CreateChannel } from '../components/channel/CreateChannel'
import {
  fakeDocStore as docStore,
  FAKE_STAGING_DEVICE,
  fakeStaged,
} from './fakeModules'
import {
  createFakeApp,
  mountAs,
  pendingWork,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

async function creatingAChannel() {
  const me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me' })
  mountAs(me)
  await restoredAs(me)
  const onCreated = vi.fn()
  render(<CreateChannel onCancel={() => {}} onCreated={onCreated} />)
  return onCreated
}

describe('integration: creating a channel', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    fakeStaged.clear()
  })
  afterEach(cleanup)

  it('stages the picked images and names them in one command', async () => {
    const user = userEvent.setup()
    const onCreated = await creatingAChannel()
    await user.type(
      screen.getByPlaceholderText(/e\.g\. John Williams/),
      'Fresh voice',
    )
    await user.type(
      screen.getByPlaceholderText('Short description'),
      '  about things  ',
    )
    const [avatarInput, coverInput] = Array.from(
      document.querySelectorAll<HTMLInputElement>('input[type="file"]'),
    )
    await user.upload(
      avatarInput,
      new File(['a face'], 'face.png', { type: 'image/png' }),
    )
    await user.upload(
      coverInput,
      new File(['a view'], 'view.webp', { type: 'image/webp' }),
    )
    await user.click(screen.getByRole('radio', { name: /Private/ }))
    await user.click(screen.getByRole('button', { name: 'Create channel' }))

    await waitFor(() => expect(onCreated).toHaveBeenCalled())
    const creates = pendingWork().filter((w) => w.verb === 'create-channel')
    expect(creates).toHaveLength(1)
    const create = creates[0] as {
      name: string
      description: string
      visibility: string
      avatar: { stagedID: string; mimeType: string }
      cover: { stagedID: string; mimeType: string }
      device: string
      channelID: string
    }
    expect(create.name).toBe('Fresh voice')
    expect(create.description).toBe('about things')
    expect(create.visibility).toBe('private')
    expect(create.device).toBe(FAKE_STAGING_DEVICE)
    expect(create.avatar.mimeType).toBe('image/png')
    expect(create.cover.mimeType).toBe('image/webp')
    const bytes = (id: string) =>
      new TextDecoder().decode(fakeStaged.get(id) ?? new Uint8Array())
    expect(bytes(create.avatar.stagedID)).toBe('a face')
    expect(bytes(create.cover.stagedID)).toBe('a view')
    expect(create.channelID).toMatch(/^[a-z2-7]+$/)
  })

  it('names no device when nothing was picked', async () => {
    const user = userEvent.setup()
    const onCreated = await creatingAChannel()
    await user.type(
      screen.getByPlaceholderText(/e\.g\. John Williams/),
      'Plain voice',
    )
    await user.click(screen.getByRole('button', { name: 'Create channel' }))

    await waitFor(() => expect(onCreated).toHaveBeenCalled())
    const [create] = pendingWork() as {
      verb: string
      visibility: string
      showOnProfile: boolean
      device?: string
      avatar?: unknown
    }[]
    expect(create.verb).toBe('create-channel')
    expect(create.visibility).toBe('public')
    expect(create.showOnProfile).toBe(true)
    expect(create.device).toBeUndefined()
    expect(create.avatar).toBeUndefined()
  })
})
