// A page landing on somebody, on both platforms.
//
// The Curator reads them now (`pin_curator::visit_person`), through the crawl's network so
// their own instances are asked first, records what it read in the crawl's index, and
// answers with it — one read where the page used to resolve and download on its own and
// then ask the crawl to read the same person again. From the tab's own engine in a
// browser, from the native Curator over IPC on desktop.

import { visit_person } from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import type { DirectoryRecord } from './directories'
import { openDocs } from './docs'
import { inTauri } from './openExternal'

/** What reading somebody found. `absent` is somebody answering that they publish no
 *  directory; `unreachable` is nobody answering, which says nothing about them. */
export type Visit =
  | { kind: 'read'; record: DirectoryRecord }
  | { kind: 'absent' }
  | { kind: 'unreachable'; reason: string }

export async function visitPerson(
  appKeyHex: string,
  did: string,
): Promise<Visit> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return JSON.parse(
      await invoke<string>('curator_visit_person', { appKeyHex, did }),
    ) as Visit
  }
  await openDocs(appKeyHex)
  await ensureWasm()
  return JSON.parse(await visit_person(appKeyHex, did)) as Visit
}
