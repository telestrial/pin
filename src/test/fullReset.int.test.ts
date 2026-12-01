// The full reset, as the screen sees it.
//
// Emptying the Sia scope is the Curator's (`reset-account`, `pin_curator::reset`, tested
// there). What this tier owns is the order: the device is cleared only after the Curator
// says nothing is left, and a reset that did not finish clears nothing.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)

import { confirmFullReset } from '../lib/fullReset'
import { fakeReset } from './fakeModules'

describe('integration: full reset', () => {
  beforeEach(() => {
    localStorage.setItem('kept', 'yes')
    vi.spyOn(window, 'prompt').mockReturnValue('RESET')
    vi.spyOn(window, 'alert').mockImplementation(() => {})
  })
  afterEach(() => {
    vi.restoreAllMocks()
    localStorage.clear()
    fakeReset.answer = { ok: { deleted: 0 } }
  })

  it('clears nothing on this device when the Curator says something is still held', async () => {
    fakeReset.answer = {
      error: {
        kind: 'failed',
        message: '2 object(s) could not be deleted from Sia',
      },
    }
    expect(await confirmFullReset()).toBe(false)
    expect(localStorage.getItem('kept')).toBe('yes')
    expect(window.alert).toHaveBeenCalledWith(
      expect.stringContaining('2 object(s) could not be deleted'),
    )
  })

  it('clears the device once the Curator says the scope is empty', async () => {
    fakeReset.answer = { ok: { deleted: 3 } }
    expect(await confirmFullReset()).toBe(true)
    expect(localStorage.getItem('kept')).toBeNull()
    expect(window.alert).not.toHaveBeenCalled()
  })

  it('does nothing without the typed confirmation', async () => {
    vi.mocked(window.prompt).mockReturnValue('reset')
    fakeReset.answer = { ok: { deleted: 3 } }
    expect(await confirmFullReset()).toBe(false)
    expect(localStorage.getItem('kept')).toBe('yes')
  })
})
