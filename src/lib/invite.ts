// Inviting a person to one of this identity's members-only channels, by did:dht alone.
//
// Above the seating itself (`inviteMember`) because it reads first: an invitation is sealed
// to the encryption key the person's directory publishes, and somebody whose directory
// carries none cannot be invited until it does.

import { channelKeyFromBase64 } from '../core/crypto'
import { readDirectory } from './directories'
import { inviteMember, type Seat } from './members'

/** Thrown when a person publishes no encryption key, so nothing can be sealed to them. */
export class NoEncryptionKey extends Error {
  constructor() {
    super(
      'They haven’t published an encryption key yet, so an invitation can’t be sealed to them.',
    )
  }
}

/** Invite `did`. `channelKey` is K, base64, as an owned channel stores it. */
export async function invitePerson(
  appKeyHex: string,
  channelKey: string,
  did: string,
): Promise<Seat> {
  const record = await readDirectory(appKeyHex, did)
  if (!record?.encKey) throw new NoEncryptionKey()
  return inviteMember(
    appKeyHex,
    channelKeyFromBase64(channelKey),
    did,
    record.encKey,
  )
}
