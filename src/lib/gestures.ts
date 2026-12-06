// What follows this identity's own acts, on both platforms: asking the loops to run after a
// record was deleted some other way than through its command, and which collections hold
// those acts. The acts themselves are Curator commands (`lib/api`).

import {
  ask_after_own_act,
  comment_collection,
  endorse_collection,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(cmd, args)
}

/** Ask delivery, the directory and the fold to run now, after an own act's record was
 *  deleted some way other than through its command — as the withdrawal ledger retries one. */
export async function askAfterOwnAct(): Promise<void> {
  if (inTauri()) {
    return call<void>('curator_ask_after_own_act', {})
  }
  await ensureWasm()
  ask_after_own_act()
}

/** Whether records in `collection` are this identity's own acts — gestures or comments —
 *  whose delete has to ask the Curator, which no longer wakes on them. The Curator's own
 *  spellings of both. */
export async function isOwnActCollection(collection: string): Promise<boolean> {
  await ensureWasm()
  return (
    collection === endorse_collection() || collection === comment_collection()
  )
}
