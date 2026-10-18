// Who the mention picker can offer, from the Curator's crawl index, on both platforms.
//
// Everyone the index holds, ranked in Rust (`pin_curator::people`): the people in `context`
// first, then those this identity follows, then the people they follow, then everyone else,
// by name within each. From the tab's own engine in a browser, from the native Curator over
// IPC on desktop.

import { mention_candidates } from '../../crates/pin-core/pkg/pin_core.js'
import type { ReachablePerson } from '../core/network'
import { ensureWasm } from '../core/wasm'
import { openDocs } from './docs'
import { inTauri } from './openExternal'

export async function mentionCandidates(
  appKeyHex: string,
  context: string[],
): Promise<ReachablePerson[]> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return invoke<ReachablePerson[]>('curator_mention_candidates', {
      appKeyHex,
      context,
    })
  }
  await openDocs(appKeyHex)
  await ensureWasm()
  return JSON.parse(
    await mention_candidates(appKeyHex, context),
  ) as ReachablePerson[]
}
