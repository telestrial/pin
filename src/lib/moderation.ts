// Who this identity has muted and blocked — Curator records, never settings, and never
// published. Muting is a command and the lists are a read (`pin_curator::api`); a block is
// the `block` and `unblock` commands, which take more than a record (`pending::block`).

import type { Moderation } from '../core/moderation'
import { call, read, readCollections } from './api'
import { openDocs } from './docs'

export type { Moderation } from '../core/moderation'

/** The lists a mute is put on, by their collection names. */
export type ModerationList = 'mute-person' | 'mute-channel'

/** Everything muted and blocked. */
export async function readModeration(appKeyHex: string): Promise<Moderation> {
  await openDocs(appKeyHex)
  const answer = await read({ read: 'moderation' })
  if (answer.error) throw new Error(answer.error.message)
  return answer.ok as Moderation
}

/** Mute `id` (a did:dht on `mute-person`, a channelID on `mute-channel`), or unmute it.
 *  Muting what is already muted keeps when it was first muted. */
export async function setModeration(
  appKeyHex: string,
  list: ModerationList,
  id: string,
  on: boolean,
): Promise<void> {
  await openDocs(appKeyHex)
  const answer = await call(
    list === 'mute-person'
      ? { verb: on ? 'mute-person' : 'unmute-person', did: id }
      : list === 'mute-channel'
        ? { verb: on ? 'mute-channel' : 'unmute-channel', channelID: id }
        : // Not a list a mute is put on: a block is the `block` command.
          (() => {
            throw new Error(`not a list a mute is put on: ${list}`)
          })(),
  )
  if (answer.error) throw new Error(answer.error.message)
}

/** The collections a change to which can move the lists. */
export async function moderationCollections(): Promise<string[]> {
  return readCollections({ read: 'moderation' })
}
