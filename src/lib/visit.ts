// A page landing on somebody, or on a channel: the Curator's `person` and `channel-by-key`
// reads (`pin_curator::api::Read`).
//
// The Curator reads them now, through the crawl's network so their own instances are asked
// first, records what it read in the crawl's index, and answers with it.

import type { ChannelManifest } from '../core/types'
import { read } from './api'
import type { Conversation } from './channelConversations'
import type { ChannelProfile } from './channelLocator'
import type { Aggregate } from './channelTallies'
import type { DirectoryRecord } from './directories'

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
export async function visitPerson(did: string): Promise<Visit> {
  return readPerson(did, true)
}

/** Read somebody for a screen that is not looking at them — a name, a portal, a follow
 *  (`pin_curator::look_up_person`): as `visitPerson`, counted as no look. */
export async function lookUpPerson(did: string): Promise<Visit> {
  return readPerson(did, false)
}

async function readPerson(did: string, view: boolean): Promise<Visit> {
  const answer = await read({ read: 'person', did, view })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok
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
  channelKey: string,
  author: string,
): Promise<ChannelVisit> {
  return readChannel(channelKey, author, true)
}

/** A channel read by the Curator as a visit reads it, counting no view
 *  (`pin_curator::read_channel_now`): for a read no page landed on, such as a portal in a
 *  feed. */
export async function readChannelNow(
  channelKey: string,
  author: string,
): Promise<ChannelVisit> {
  return readChannel(channelKey, author, false)
}

async function readChannel(
  channelKey: string,
  author: string,
  view: boolean,
): Promise<ChannelVisit> {
  const answer = await read({
    read: 'channel-by-key',
    channelKey,
    author,
    view,
  })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok
}
