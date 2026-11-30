// Saving a file to the library, as the screen sees it.
//
// The file is handed to the Curator on this device and named by `save-to-library`; the
// Curator's pending loop uploads it and records it as a library pin (`pin_curator::pending`,
// tested there). What this tier owns is what the command names and that the save shows in
// flight at once.

import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { PinSidebar } from '../components/pin/PinSidebar'
import { saveToLibrary } from '../lib/library'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore, fakeStaged } from './fakeModules'
import {
  createFakeApp,
  mountAs,
  pendingWork,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

describe('integration: saving a file to the library', () => {
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    fakeStaged.clear()
    const me = createFakeApp().createAccount({
      did: 'did:plc:me',
      handle: 'me',
    })
    mountAs(me)
    await restoredAs(me)
  })
  afterEach(cleanup)

  it('stages the file, names it in the command, and shows the save in flight', async () => {
    render(<PinSidebar />)
    await saveToLibrary(
      new File(['hello'], 'notes.txt', { type: 'text/plain' }),
    )

    const [stagedID] = [...fakeStaged.keys()]
    expect(new TextDecoder().decode(fakeStaged.get(stagedID))).toBe('hello')
    expect(pendingWork()).toEqual([
      {
        verb: 'save-to-library',
        file: {
          from: 'staged',
          stagedID,
          mimeType: 'text/plain',
          filename: 'notes.txt',
        },
        savedAt: expect.any(String),
        device: expect.any(String),
      },
    ])
    expect(usePendingStore.getState().commands).toHaveLength(1)
    expect(await screen.findByText('Saving to your library')).toBeVisible()
  })

  it('names a file with no type as bytes', async () => {
    await saveToLibrary(new File(['x'], 'blob'))
    expect(pendingWork()[0]).toMatchObject({
      file: { mimeType: 'application/octet-stream', filename: 'blob' },
    })
  })
})
