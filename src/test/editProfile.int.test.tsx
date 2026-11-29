// Saving a profile, as the screen sees it.
//
// The text is one command, applied at once. The images are another: picked files are
// staged on this device and `set-profile-images` names them, and the Curator's pending loop
// uploads them, points the profile at them and frees what they replace
// (`pin_curator::pending`, tested there). What this tier owns is the screen's half — what
// the command says for what was picked and removed.

import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { EditProfile } from '../components/EditProfile'
import { useAuthStore } from '../stores/auth'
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

const OLD_AVATAR = 'sia://host/objects/old-avatar/shared#encryption_key=a'
const OLD_COVER = 'sia://host/objects/old-cover/shared#encryption_key=c'

async function editingAProfileWithBothImages(onSaved = vi.fn()) {
  const me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me' })
  mountAs(me)
  await restoredAs(me)
  useAuthStore.setState({
    profile: {
      $type: 'dev.sia.pin.profile',
      username: 'me',
      avatarURL: OLD_AVATAR,
      coverURL: OLD_COVER,
      updatedAt: '2026-11-01T00:00:00.000Z',
    },
  })
  render(<EditProfile onCancel={() => {}} onSaved={onSaved} />)
  return onSaved
}

describe('integration: saving a profile', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
    fakeStaged.clear()
  })
  afterEach(cleanup)

  it('stages a picked avatar and names it, with a removed cover, in one save', async () => {
    const user = userEvent.setup()
    const onSaved = await editingAProfileWithBothImages()
    const [avatarInput] = Array.from(
      document.querySelectorAll<HTMLInputElement>('input[type="file"]'),
    )
    await user.upload(
      avatarInput,
      new File(['a face'], 'face.png', { type: 'image/png' }),
    )
    await user.click(screen.getByRole('button', { name: 'Remove cover' }))
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    const saves = pendingWork().filter((w) => w.verb === 'set-profile-images')
    expect(saves).toHaveLength(1)
    const save = saves[0] as {
      avatar: { set: string }
      cover: unknown
      device: string
    }
    expect(save.cover).toBe('remove')
    expect(save.device).toBe(FAKE_STAGING_DEVICE)
    expect(new TextDecoder().decode(fakeStaged.get(save.avatar.set))).toBe(
      'a face',
    )
  })

  it('sends no image save when no image was touched', async () => {
    const user = userEvent.setup()
    const onSaved = await editingAProfileWithBothImages()
    await user.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() => expect(onSaved).toHaveBeenCalled())
    expect(pendingWork()).toHaveLength(0)
  })
})
