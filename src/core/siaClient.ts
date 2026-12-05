// Sia's object shapes as the Curator's `slabs` read hands them over, and the AppKey's
// public key. Connecting and reading bytes are in lib/sia.
//
// The object descriptors below arrive from the Curator's `slabs` read as JSON, and
// `JSON.parse` is typed `any`, so a field the Rust side spells differently deserializes
// to `undefined` with neither compiler objecting. The guard is a test in pin-sia that
// asserts the serialized key names.

import { sia_public_key } from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from './wasm'

/** One slab's contribution to an object.
 *
 *  `length` is the byte slice this object occupies in the slab; summing it across an
 *  object gives that object's content size, and across a scope gives what the storage
 *  meter shows. `minShards` is how many sectors are needed to recover the data, which
 *  is what repack multiplies by the shard size to get a slab's usable capacity.
 *
 *  Mirrors `sia_storage::Slab`'s serde output, which is what arrives over either hop. */
export type Slab = {
  encryptionKey: string
  minShards: number
  sectors: unknown[]
  offset: number
  length: number
}

/** A pinned object reduced to the plain data its consumers actually read —
 *  serializable, so it survives the hop to whichever implementation is in use. */
export type PinnedObjectInfo = {
  id: string
  // ISO 8601, stamped by the indexer rather than by us — so two objects can be ordered
  // by it with no clock of ours in the way, and a metadata write leaves it alone.
  createdAt: string
  /** What the object says it is, in metadata only its owner can read.
   *
   *  Pin's objects are otherwise anonymous: what an object holds is answered by a
   *  record in the doc naming it, which a device that has just signed in does not have
   *  yet. This travels with the object, comes back decrypted from the same walk the
   *  storage meter runs, and does not cross a share.
   *
   *  `''` for an untagged object, which is everything the app uploads through this
   *  seam — only the Curator's snapshot writes one, and it reaches Sia without passing
   *  through here; the Curator's restore is what reads it. */
  metadata: string
  slabs: Slab[]
}

/** The ed25519 public key an AppKey authors under. Needs no session. */
export async function readAppKeyPublicKey(appKeyHex: string): Promise<string> {
  await ensureWasm()
  return sia_public_key(appKeyHex)
}
