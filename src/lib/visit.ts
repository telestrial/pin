// A page landing on somebody, or on a channel, on both platforms.
//
// The Curator reads them now (`pin_curator::visit_person`), through the crawl's network so
// their own instances are asked first, records what it read in the crawl's index, and
// answers with it — one read where the page used to resolve and download on its own and
// then ask the crawl to read the same person again. From the tab's own engine in a
// browser, from the native Curator over IPC on desktop.

import {
  visit_channel,
  visit_person,
} from '../../crates/pin-core/pkg/pin_core.js'
import { channelKeyFromBase64 } from '../core/crypto'
import type { ChannelManifest } from '../core/types'
import { ensureWasm } from '../core/wasm'
import type { Conversation } from './channelConversations'
import type { ChannelProfile } from './channelLocator'
import type { Aggregate } from './channelTallies'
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

/** How current a read is (`pin_curator::Freshness`): `fresh` when the channel's pointer
 *  named it now, `held` when the pointer named nothing or nobody answered and this is what
 *  this identity read last — what an author offline past the pointer's expiry leaves. */
export type Freshness = 'fresh' | 'held'

/** What opening a channel found. `membersOnly` is a channel whose posts only its members
 *  may read, with the profile its page shows; `notInvited` one only members may see at
 *  all; `opening` one this identity is a member of and holds no key for yet; `absent`
 *  nothing published and nothing held; `deleted` one its author deleted. */
export type ChannelVisit =
  | {
      kind: 'read'
      manifest: ChannelManifest
      tallies: Record<string, Aggregate> | null
      conversations: Record<string, Conversation> | null
      freshness: Freshness
    }
  | { kind: 'membersOnly'; profile: ChannelProfile; freshness: Freshness }
  | { kind: 'notInvited' }
  | { kind: 'opening' }
  | { kind: 'absent' }
  | { kind: 'deleted' }
  | { kind: 'unreachable'; reason: string }

/** A page landing on a channel: the Curator reads it, records the sighting, and answers
 *  with what it found — on a read, with the counts and conversations its posts show. */
export async function visitChannel(
  appKeyHex: string,
  channelKeyB64: string,
  author: string,
): Promise<ChannelVisit> {
  const channelKey = channelKeyFromBase64(channelKeyB64)
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return JSON.parse(
      await invoke<string>('curator_visit_channel', {
        appKeyHex,
        channelKey: Array.from(channelKey),
        author,
      }),
    ) as ChannelVisit
  }
  await openDocs(appKeyHex)
  await ensureWasm()
  return JSON.parse(
    await visit_channel(appKeyHex, channelKey, author),
  ) as ChannelVisit
}
