// A page landing on somebody, or on a channel, on both platforms.
//
// The Curator reads them now (`pin_curator::visit_person`), through the crawl's network so
// their own instances are asked first, records what it read in the crawl's index, and
// answers with it — one read where the page used to resolve and download on its own and
// then ask the crawl to read the same person again. From the tab's own engine in a
// browser, from the native Curator over IPC on desktop.

import {
  look_up_person,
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
 *  directory; `unreachable` is nobody answering, which says nothing about them. A `held`
 *  read is the record this identity holds for them, answered because their pointer named
 *  nothing or nobody answered: it may be shown and used for what it names, and never says
 *  anything is gone, since what was published after it was read is not in it. */
export type Visit =
  | { kind: 'read'; record: DirectoryRecord; freshness: Freshness }
  | { kind: 'absent' }
  | { kind: 'unreachable'; reason: string }

/** A page landing on somebody (`pin_curator::visit_person`): read along the ladder,
 *  recorded, and counted as looking at them. */
export async function visitPerson(
  appKeyHex: string,
  did: string,
): Promise<Visit> {
  return readPerson(appKeyHex, did, 'curator_visit_person', visit_person)
}

/** Read somebody for a screen that is not looking at them — a name, a portal, a follow
 *  (`pin_curator::look_up_person`): as `visitPerson`, counted as no look. */
export async function lookUpPerson(
  appKeyHex: string,
  did: string,
): Promise<Visit> {
  return readPerson(appKeyHex, did, 'curator_look_up_person', look_up_person)
}

async function readPerson(
  appKeyHex: string,
  did: string,
  command: string,
  inTab: (appKeyHex: string, did: string) => Promise<string>,
): Promise<Visit> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return JSON.parse(
      await invoke<string>(command, { appKeyHex, did }),
    ) as Visit
  }
  await openDocs(appKeyHex)
  await ensureWasm()
  return JSON.parse(await inTab(appKeyHex, did)) as Visit
}

/** How current a read is (`pin_curator::Freshness`): `fresh` when the channel's pointer
 *  named it now, `held` when the pointer named nothing or nobody answered and this is what
 *  this identity read last — what an author offline past the pointer's expiry leaves. */
export type Freshness = 'fresh' | 'held'

/** What opening a channel found. `membersOnly` is a channel whose posts only its members
 *  may read, with the profile its page shows; `notInvited` one only members may see at
 *  all; `opening` one this identity is a member of and holds no key for yet; `absent`
 *  nothing published and nothing held; `gone` one judged gone, and why. */
export type ChannelVisit =
  | {
      kind: 'read'
      manifest: ChannelManifest
      tallies: Record<string, Aggregate> | null
      conversations: Record<string, Conversation> | null
      freshness: Freshness
    }
  | {
      kind: 'membersOnly'
      profile: ChannelProfile
      /** How many follow it, from the head of its tallies; null when none is published. */
      followers: number | null
      freshness: Freshness
    }
  | { kind: 'notInvited' }
  | { kind: 'opening' }
  | { kind: 'absent' }
  | { kind: 'gone'; why: GoneWhy }
  | { kind: 'unreachable'; reason: string }

/** Why a channel is gone. Mirrors Rust's `pin_curator::gone::Why`. */
export type GoneWhy =
  | 'deleted'
  | 'unadvertised'
  | 'unpublished'
  | 'objectMissing'

/** A page landing on a channel: the Curator reads it, records the sighting, and answers
 *  with what it found — on a read, with the counts and conversations its posts show. */
export async function visitChannel(
  appKeyHex: string,
  channelKeyB64: string,
  author: string,
): Promise<ChannelVisit> {
  return readChannel(appKeyHex, channelKeyB64, author, true)
}

/** A channel read by the Curator as a visit reads it, counting no view
 *  (`pin_curator::read_channel_now`): for a read no page landed on, such as a portal in a
 *  feed. */
export async function readChannelNow(
  appKeyHex: string,
  channelKeyB64: string,
  author: string,
): Promise<ChannelVisit> {
  return readChannel(appKeyHex, channelKeyB64, author, false)
}

async function readChannel(
  appKeyHex: string,
  channelKeyB64: string,
  author: string,
  view: boolean,
): Promise<ChannelVisit> {
  const channelKey = channelKeyFromBase64(channelKeyB64)
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return JSON.parse(
      await invoke<string>('curator_visit_channel', {
        appKeyHex,
        channelKey: Array.from(channelKey),
        author,
        view,
      }),
    ) as ChannelVisit
  }
  await openDocs(appKeyHex)
  await ensureWasm()
  return JSON.parse(
    await visit_channel(appKeyHex, channelKey, author, view),
  ) as ChannelVisit
}
