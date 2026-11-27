// A gesture of this identity's own — a like, a pin, a repost — handed to the Curator as a
// command, on both platforms.
//
// The Curator signs and writes the record, then asks delivery to knock it and the identity
// publisher to put it in the directory, so neither waits to notice a doc write. From the
// tab's own engine in a browser, from the native Curator over IPC on desktop: one
// implementation (`pin_curator::gesture`) behind both.

import {
  ask_after_own_act,
  comment_collection,
  endorse_collection,
  endorse_gesture,
  withdraw_gesture,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import type { EndorsedItem } from './engagement'
import { inTauri } from './openExternal'

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(cmd, args)
}

/** Make one gesture. Answers whether a record was written: false when the one held already
 *  says the same. `reference` is the channel author's did:dht for a public subject, null
 *  otherwise — see `referenceAuthorFor`. */
export async function endorseGesture(
  appKeyHex: string,
  kind: string,
  item: EndorsedItem,
  reference: string | null,
  now: string,
): Promise<boolean> {
  const itemJson = JSON.stringify(item)
  if (inTauri()) {
    return call<boolean>('curator_endorse', {
      appKeyHex,
      kind,
      itemJson,
      reference,
      now,
    })
  }
  await ensureWasm()
  return endorse_gesture(appKeyHex, kind, itemJson, reference ?? undefined, now)
}

/** Withdraw one gesture. Not holding it is not an error. */
export async function withdrawGesture(
  appKeyHex: string,
  kind: string,
  item: EndorsedItem,
): Promise<void> {
  const itemJson = JSON.stringify(item)
  if (inTauri()) {
    return call<void>('curator_withdraw', { appKeyHex, kind, itemJson })
  }
  await ensureWasm()
  return withdraw_gesture(appKeyHex, kind, itemJson)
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
