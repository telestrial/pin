// What this identity has deleted from its doc and a restore must not put back.
//
// The Curator remembers every deletion where the doc is not durable — a tab, whose doc is
// put back from the Sia snapshot each session — and forgets one once a snapshot without
// it is durable (`pin_curator::withdrawn`). What is left here is the boot restore's half,
// until the restore moves into the Curator too: read what is remembered, and forget what
// the whole snapshot turned out not to hold.
//
// The desktop's doc is a file that survives a restart, so it remembers nothing.

import {
  withdrawn_addresses,
  withdrawn_forget,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** A record's address, spelled the way `listAll` and the snapshot spell it. */
export function addressOf(collection: string, rkey: string): string {
  return `${collection}/${rkey}`
}

/** Every deletion this device remembers. */
export async function withdrawnAddresses(): Promise<Set<string>> {
  if (inTauri()) return new Set()
  await ensureWasm()
  return new Set(JSON.parse(await withdrawn_addresses()) as string[])
}

/** Forget these: the whole snapshot was read and they were not in it. */
export async function forgetWithdrawn(
  addresses: Iterable<string>,
): Promise<void> {
  const list = [...addresses]
  if (inTauri() || list.length === 0) return
  await ensureWasm()
  await withdrawn_forget(JSON.stringify(list))
}
