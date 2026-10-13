// What has happened to this identity — the Activity page's data, from the Curator.
//
// Worked out in Rust (`pin_curator::activity`) on both platforms and handed over a page at
// a time: from the tab's own doc in a browser, from the Curator's over IPC on desktop. One
// call per page rather than a read per record, because unread is decided by every held
// record's receipt and the list can run long.
//
// Marking hands back the items that were SHOWN, never a time, so something that arrived
// while the page was open stays unread.

import {
  activity_collections,
  activity_mark_shown,
  activity_page,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import { openDocs } from './docs'
import { inTauri } from './openExternal'

/** One thing that happened. Field names are the Rust struct's, verbatim. */
export type ActivityItem = {
  kind:
    | 'like'
    | 'pin'
    | 'repost'
    | 'follow'
    | 'comment'
    | 'mention'
    | (string & {})
  actor: string
  /** A post's subject, a channelID, this identity's did, or one of its comments' ids. */
  subject: string
  receivedAt?: string
  instance?: string
  unread: boolean
  /** The signed record — a comment's words are `body`, a public post's coordinates `ref`. */
  record?: {
    createdAt: string
    body?: string
    ref?: { didDht: string; channelID: string; publishedAt?: string }
  } & Record<string, unknown>
  /** For a mention in a POST: where the post is. There is no signed record of its own. */
  post?: { didDht: string; channelID: string; publishedAt?: string }
}

export type ActivityPage = {
  items: ActivityItem[]
  total: number
  unread: number
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(cmd, args)
}

/** `limit` items from `offset`, newest first, with totals across the whole list. A limit
 *  of zero answers the counts alone. */
export async function readActivity(
  appKeyHex: string,
  offset: number,
  limit: number,
): Promise<ActivityPage> {
  const json = inTauri()
    ? await call<string>('curator_activity_page', { appKeyHex, offset, limit })
    : await (async () => {
        await openDocs(appKeyHex)
        await ensureWasm()
        return activity_page(appKeyHex, offset, limit)
      })()
  return JSON.parse(json) as ActivityPage
}

/** Mark the items a page showed as seen. Answers how many per-device marks moved. */
export async function markActivityShown(
  appKeyHex: string,
  items: readonly ActivityItem[],
): Promise<number> {
  const itemsJson = JSON.stringify(items)
  if (inTauri())
    return call<number>('curator_activity_mark_shown', { itemsJson })
  await openDocs(appKeyHex)
  await ensureWasm()
  return activity_mark_shown(itemsJson)
}

/** The collections a change to which can move the list. */
export async function activityCollections(): Promise<string[]> {
  await ensureWasm()
  return JSON.parse(activity_collections()) as string[]
}
