// This identity's did:dht, derived from the AppKey: the key its pkarr records are signed
// with. Local compute only — publishing and resolving records are the Curator's
// (`pin-pkarr`, through its loops and reads).

import { pkarr_public_key } from '../../crates/pin-core/pkg/pin_core.js'
import { deriveDidDhtSeed } from '../core/crypto'
import { ensureWasm } from '../core/wasm'

/** A name/value pair to publish as a TXT record in a pkarr document. */
export type PkarrTxt = { name: string; value: string }

/** A pkarr identity, addressed by its z-base32 public key (the resolve key).
 *
 *  No keypair here: the signing key never leaves Rust. Everything that publishes
 *  passes the 32-byte SEED instead, which is also what crosses to the native backend —
 *  a keypair object can't travel over wasm-bindgen or IPC, and 32 bytes can. */
export type PkarrIdentity = { publicKey: string }

/** Turn a 32-byte ed25519 seed into a pkarr identity. The generic primitive under both
 *  the AppKey-derived did:dht and the K-derived channel locators. */
export async function identityFromSeed(
  seed: Uint8Array,
): Promise<PkarrIdentity> {
  await ensureWasm()
  return { publicKey: pkarr_public_key(seed) }
}

/** An identity's did:dht plus its resolve key. */
export type DidDhtIdentity = PkarrIdentity & {
  /** `did:dht:<zbase32(ed25519 pubkey)>` — the same value the Curator derives. */
  did: string
}

/** Derive this identity's did:dht from the Sia AppKey. Both the seed derivation and the
 *  key encoding are the Rust ones the Curator uses, so the two agree by construction. */
export async function deriveDidDht(
  appKeyBytes: Uint8Array,
): Promise<DidDhtIdentity> {
  const seed = await deriveDidDhtSeed(appKeyBytes)
  const identity = await identityFromSeed(seed)
  return { did: `did:dht:${identity.publicKey}`, ...identity }
}
