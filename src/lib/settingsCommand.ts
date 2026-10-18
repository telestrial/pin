// This identity's settings handed to the Curator as a command, on both platforms.
//
// The Curator seals the record under the settings key, writes `settings/self`, and asks the
// identity publisher and the engagement pass to run now, so neither waits to notice a doc
// write. From the tab's own engine in a browser, from the native Curator over IPC on
// desktop: one implementation (`pin_curator::write_settings`) behind both.

import { settings_command } from '../../crates/pin-core/pkg/pin_core.js'
import type { DispatchSettings } from '../core/settings'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** Write the whole settings record. Refused, writing nothing, when it does not read as
 *  settings. */
export async function writeSettings(
  appKeyHex: string,
  settings: DispatchSettings,
): Promise<void> {
  const settingsJson = JSON.stringify(settings)
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return invoke<void>('curator_write_settings', { appKeyHex, settingsJson })
  }
  await ensureWasm()
  return settings_command(appKeyHex, settingsJson)
}
