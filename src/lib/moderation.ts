// Who this identity has muted and blocked — Curator records, never settings, and never
// published. Read and written in Rust (`pin_curator::moderation`) on both platforms: from
// the tab's own doc in a browser, from the Curator's over IPC on desktop.

import {
  moderation_block,
  moderation_collections,
  moderation_read,
  moderation_set,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { Moderation, Undo } from '../core/moderation'
import { ensureWasm } from '../core/wasm'
import { openDocs } from './docs'
import { inTauri } from './openExternal'

export type { Moderation } from '../core/moderation'

/** The lists by their collection names, which is how the Curator takes them. */
export type ModerationList = 'block' | 'mute-person' | 'mute-channel'

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(cmd, args)
}

export async function readModeration(appKeyHex: string): Promise<Moderation> {
  const json = inTauri()
    ? await call<string>('curator_moderation_read', {})
    : await (async () => {
        await openDocs(appKeyHex)
        await ensureWasm()
        return moderation_read()
      })()
  return JSON.parse(json) as Moderation
}

/** Put `id` (a did:dht, or a channelID for `mute-channel`) on `list`, or take it off.
 *  Answers whether anything was written; putting on something already there writes
 *  nothing, and keeps when it was first put there. */
export async function setModeration(
  appKeyHex: string,
  list: ModerationList,
  id: string,
  on: boolean,
): Promise<boolean> {
  const at = new Date().toISOString()
  if (inTauri())
    return call<boolean>('curator_moderation_set', { list, id, on, at })
  await openDocs(appKeyHex)
  await ensureWasm()
  return moderation_set(list, id, on, at)
}

/** Block `did`, recording what the block took away so an unblock can put it back. Answers
 *  whether anything was written: a block already standing keeps what it was made with.
 *  Lifting one goes through `setModeration(appKeyHex, 'block', did, false)`. */
export async function blockPerson(
  appKeyHex: string,
  did: string,
  undo: Undo,
  at: string,
): Promise<boolean> {
  const undoJson = JSON.stringify(undo)
  if (inTauri())
    return call<boolean>('curator_moderation_block', { did, at, undoJson })
  await openDocs(appKeyHex)
  await ensureWasm()
  return moderation_block(did, at, undoJson)
}

/** The collections a change to which can move the lists. */
export async function moderationCollections(): Promise<string[]> {
  await ensureWasm()
  return JSON.parse(moderation_collections()) as string[]
}
