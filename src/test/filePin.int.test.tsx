// Keeping one file of somebody else's post, as the screen sees it.
//
// The press is a `pin` naming the post and the file's content hash, which is the file wherever
// its bytes are kept; the Curator's side is tested in `pin_curator::pending`. What this tier
// owns is what the press names, and that it shows at once.

import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { FilePinButton } from '../components/pin/FilePinButton'
import type { AttachmentRef } from '../core/types'
import { fakeDocStore as docStore } from './fakeModules'
import {
  createFakeApp,
  mountAs,
  pendingWork,
  pinsFromCurator,
  resetAllStores,
} from './setupFakeApp'

const CHANNEL = 'theirchannel0001'
const POST_AT = '2026-11-01T00:00:00.000Z'
const PHOTO: AttachmentRef = {
  url: 'sia://host/objects/photo/shared#encryption_key=p',
  mimeType: 'image/png',
  byteSize: 64,
  contentHash: 'bafkphoto',
}

async function asBob() {
  const bob = createFakeApp().createAccount({ did: 'did:plc:bob', handle: 'b' })
  mountAs(bob)
  await pinsFromCurator(bob)
}

describe('integration: keeping a file', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })
  afterEach(cleanup)

  it('names the post and the file by its content hash, and shows it kept at once', async () => {
    await asBob()
    render(
      <FilePinButton
        attachment={PHOTO}
        channelID={CHANNEL}
        publishedAt={POST_AT}
      />,
    )

    await userEvent.click(
      screen.getByRole('button', { name: /Pin this file to your library/ }),
    )

    expect(pendingWork()).toEqual([
      {
        verb: 'pin',
        target: { channelID: CHANNEL, publishedAt: POST_AT, file: 'bafkphoto' },
        pinnedAt: expect.any(String),
      },
    ])
    expect(
      screen.getByRole('button', {
        name: /Remove this file from your library/,
      }),
    ).toHaveAttribute('aria-pressed', 'true')
  })

  it('offers nothing for a file with no content hash to keep it by', async () => {
    await asBob()
    render(
      <FilePinButton
        attachment={{ ...PHOTO, contentHash: undefined }}
        channelID={CHANNEL}
        publishedAt={POST_AT}
      />,
    )
    expect(screen.queryByRole('button')).toBeNull()
  })
})
