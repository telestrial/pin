// Module-mock factories for integration tests, intentionally lean to avoid
// circular imports. vi.mock factories run at module-resolution time and
// CANNOT transitively depend on the production code they're replacing.
//
// Test files use these as factories:
//
//   vi.mock('../lib/pkarr', async () =>
//     (await import('./fakeModules')).fakePkarrModule(),
//   )
//
// State (the current FakeWorld) lives here too, so the factories don't have
// to reach into a heavier module. setupFakeApp.ts pulls in production stores
// and is loaded lazily inside test bodies — never at mock-resolution time.
//
// Sia is NOT mocked here. It used to be, back when the client was a thin wrapper
// over a JS SDK that a factory could swap out. The implementation is Rust now, so
// there is no module to intercept — tests inject a `FakeSiaClient` at the
// `SiaClient` seam instead, which is where the app's dependency always was.

import {
  api_plan_over,
  api_read_over,
  channel_check_followers,
  channel_deleted_pointer,
  channel_id,
  channel_open,
  channel_open_blob,
  channel_open_follower_count,
  channel_open_profile,
  channel_read_errors,
  channel_seal,
  channel_seal_tallies,
  channel_sighting_after,
  channel_visit_miss,
  comment_collection,
  comment_plan,
  comment_withdrawal_plan,
  content_hash,
  curator_read_collections,
  decrypt_for_channel,
  derive_did_dht_seed,
  derive_published_key,
  directory_collection,
  directory_record_from,
  encrypt_for_channel,
  endorse_collection,
  gesture_record,
  gesture_rkey,
  ladder_decide,
  manifest_stamp_conversations,
  membership_collection,
  pending_cancelled,
  person_sighting_after,
  pkarr_chunk_txt,
  pkarr_public_key,
  pkarr_rejoin_txt,
  publish_state_after,
  published_channel_rkey,
  published_collection,
  sighting_channel_rkey,
  sighting_collection,
  sighting_person_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../core/wasm'
import type { FakeWorld } from './fakeSia'
import { fakeObjectID, fakeShareURL } from './shareURL'

let currentWorld: FakeWorld | null = null

/** What each fake tallies object was sealed from, by object id — what a member's key would
 *  open it to. Kept beside the world rather than in it, since no real store holds it. */
const sealedTallies = new Map<string, string>()

export function setCurrentWorld(world: FakeWorld | null): void {
  currentWorld = world
}

export function getCurrentWorld(): FakeWorld {
  if (!currentWorld) {
    throw new Error(
      'No fake world configured. Call createFakeApp() in your test setup.',
    )
  }
  return currentWorld
}

// ---------------------------------------------------------------------------
// lib/pkarr replacement
// ---------------------------------------------------------------------------

// Deterministic identity from a 32-byte seed: hex of the seed is the "public
// key". Same seed (K-derived locator seed, or AppKey-derived did:dht seed) →
// same key, so channelLocator publish/resolve round-trip through world.pkarr.
type FakeTxt = { name: string; value: string }

function fakePublicKey(seed: Uint8Array): string {
  return Array.from(seed)
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('')
}

// ---------------------------------------------------------------------------
// lib/channelLocatorNative replacement
// ---------------------------------------------------------------------------

// The channel round-trip is sequenced in Rust now (pin_channel), and BOTH of its halves
// went with it: it uses the Rust Sia session rather than the `SiaClient` tests inject,
// and it reaches pkarr itself. So neither of the old interception points can see it, and
// the fake has to stand in for the whole round-trip.
//
// It models the same thing the real one does, over the FakeWorld: a pointer keyed by the
// K-derived locator seed, and the manifest as an object in the author's scope.
//
// The seal is REAL — the same Rust object format and AES the production path uses. Only Sia
// and pkarr are faked, because those are the network. Faking the format too would make the cached blob
// something no other code could open, and a test that checks the cache holds a genuinely
// sealed manifest would fail against a fake rather than against the code.
function locatorKeyFor(channelKey: Uint8Array): string {
  return `loc-${fakePublicKey(channelKey)}`
}

/** A channel's manifest pointer expired: its author offline past Mainline's ~2h, the DHT
 *  answering that nothing is published, the object still held. */
export function expireChannelPointer(channelKey: Uint8Array): void {
  getCurrentWorld().pkarr.delete(locatorKeyFor(channelKey))
}

/** Nobody answers for a channel's manifest pointer. */
export function unanswerChannelPointer(channelKey: Uint8Array): void {
  fakeUnansweredKeys.add(locatorKeyFor(channelKey))
}

/** Publish a channel's manifest into the fake world alone — the object and the pointer, and
 *  nothing in this identity's doc. How a test puts up somebody ELSE's channel; this
 *  identity's own go through the commit, which also records them. */
export function publishInWorld(
  appKeyHex: string,
  channelKey: Uint8Array,
  manifestJson: string,
) {
  const world = getCurrentWorld()
  const id = world.nextObjectID()
  const blob = channel_seal(appKeyHex, channelKey, 'manifest', manifestJson)
  world.objects.set(id, {
    id,
    bytes: new TextEncoder().encode(blob),
    createdAt: new Date(),
    metadata: '',
  })
  const itemURL = fakeShareURL(id)
  world.pkarr.set(locatorKeyFor(channelKey), [{ name: '_c0', value: itemURL }])
  return { locatorKey: locatorKeyFor(channelKey), objectId: id, itemURL, blob }
}

// A channel's tallies live under their OWN pkarr key, not the manifest's. Modelled that way
// here too: sharing one key would let a test pass over a arrangement where publishing
// counts overwrote the pointer to the posts.
const talliesKeyFor = (channelKey: Uint8Array) =>
  `eng-${fakePublicKey(channelKey)}`

// And conversations under a third key, for the same reason: a shared one would let a test
// pass over an arrangement where publishing the words overwrote the pointer to the counts.
const conversationsKeyFor = (channelKey: Uint8Array) =>
  `cnv-${fakePublicKey(channelKey)}`

export function fakeChannelLocatorNativeModule() {
  return {
    // The commit's network half over the fake world, and its doc half by the Rust rule
    // (`publish_state_after`) applied to the fake doc: the publish state, the blob under
    // `channel/<id>`, and the generation two back reclaimed.
    commitOwnManifest: async (
      appKeyHex: string,
      channelKey: Uint8Array,
      manifestJson: string,
    ) => {
      const world = getCurrentWorld()
      // The commit sets `conversations` from whether the channel's conversations are
      // published, which in this world is whether their pointer is.
      const published = publishInWorld(
        appKeyHex,
        channelKey,
        manifest_stamp_conversations(
          manifestJson,
          world.pkarr.has(`cnv-${fakePublicKey(channelKey)}`),
        ),
      )
      const { objectId: id, itemURL, blob } = published

      const docs = fakeDocsModule()
      const channelID = channel_id(channelKey)
      const coll = published_collection()
      const rkey = published_channel_rkey(channelID)
      const key = derive_published_key(Uint8Array.fromHex(appKeyHex))
      // A record that will not open reads as absent, as `read_published` reads it.
      const held = fakeDocStore.get(`${coll}/${rkey}`)
      let prev: string | undefined
      try {
        prev = held
          ? decrypt_for_channel(key, new TextDecoder().decode(held))
          : undefined
      } catch {
        prev = undefined
      }
      const { state, reclaim } = JSON.parse(
        publish_state_after(prev, id, itemURL),
      ) as { state: unknown; reclaim: string | null }
      await docs.putRecord(
        coll,
        rkey,
        new TextEncoder().encode(
          encrypt_for_channel(key, JSON.stringify(state)),
        ),
      )
      await docs.putRecord('channel', channelID, new TextEncoder().encode(blob))
      if (reclaim) world.objects.delete(reclaim)
      return published
    },

    resolveLocator: async (channelKey: Uint8Array, author: string) => {
      await ensureWasm()
      const world = getCurrentWorld()
      const picked = pickManifestURL(channelKey)
      // As `pin_curator::resolve_channel` reports them, in its own words.
      const [readDeleted, readGone] = channel_read_errors()
      if (picked.kind === 'absent') return null
      if (picked.kind === 'unknown') throw new Error('nobody answered')
      if (picked.kind === 'deleted') throw new Error(readDeleted)
      const itemURL = picked.url
      const id = fakeObjectID(itemURL) ?? ''
      const bytes = world.objects.get(id)?.bytes
      // The pointer outliving its object: deleted with its bytes reclaimed, or a pointer
      // two generations old.
      if (!bytes) throw new Error(`${readGone}: ${itemURL}`)
      const blob = new TextDecoder().decode(bytes)
      return {
        manifestJson: await channel_open_blob(
          channelKey,
          author,
          blob,
          undefined,
        ),
        blob,
        held: picked.freshness === 'held',
      }
    },

    resolveProfile: async (channelKey: Uint8Array, author: string) => {
      await ensureWasm()
      const world = getCurrentWorld()
      const picked = pickManifestURL(channelKey)
      if (picked.kind === 'unknown') throw new Error('nobody answered')
      if (picked.kind !== 'url') return null
      const itemURL = picked.url
      const bytes = world.objects.get(fakeObjectID(itemURL) ?? '')?.bytes
      if (!bytes) throw new Error(`Object not found: ${itemURL}`)
      return (
        channel_open_profile(
          channelKey,
          author,
          new TextDecoder().decode(bytes),
        ) ?? null
      )
    },

    republishPointer: async (channelKey: Uint8Array, itemURL: string) => {
      getCurrentWorld().pkarr.set(locatorKeyFor(channelKey), [
        { name: '_c0', value: itemURL },
      ])
    },

    markChannelDeleted: async (channelKey: Uint8Array) => {
      getCurrentWorld().pkarr.set(locatorKeyFor(channelKey), [
        { name: '_c0', value: channel_deleted_pointer() },
      ])
    },

    openBlob: async (channelKey: Uint8Array, author: string, blob: string) =>
      channel_open_blob(channelKey, author, blob, undefined),

    resolveTalliesUrl: async (channelKey: Uint8Array) => {
      const picked = pickTalliesURL(channelKey)
      if (picked.kind === 'unknown') throw new Error('nobody answered')
      if (picked.kind !== 'url') return null
      return { url: picked.url, held: picked.freshness === 'held' }
    },

    fetchTallies: async (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
    ) => {
      const world = getCurrentWorld()
      const id = fakeObjectID(itemURL) ?? ''
      const bytes = world.objects.get(id)?.bytes
      if (!bytes) throw new Error(`Object not found: ${itemURL}`)
      return channel_open(
        channelKey,
        'tallies',
        author,
        new TextDecoder().decode(bytes),
      )
    },

    // The real head reader and the real checks. The one thing faked is opening the body:
    // no fake member holds a climbed key, so the plaintext the fake sealed stands in for
    // what that key would open.
    auditFollowers: async (
      channelKey: Uint8Array,
      author: string,
      viewer: string | undefined,
    ) => {
      const world = getCurrentWorld()
      const picked = pickTalliesURL(channelKey)
      if (picked.kind === 'unknown') throw new Error('nobody answered')
      if (picked.kind !== 'url') return null
      const itemURL = picked.url
      const id = fakeObjectID(itemURL) ?? ''
      const bytes = world.objects.get(id)?.bytes
      if (!bytes) throw new Error(`Object not found: ${itemURL}`)
      const head =
        channel_open_follower_count(
          channelKey,
          author,
          new TextDecoder().decode(bytes),
        ) ?? undefined
      const json = sealedTallies.get(id)
      if (json === undefined) throw new Error(`no read key for ${itemURL}`)
      const { deriveChannelID } = await import('../core/crypto')
      const audit = JSON.parse(
        channel_check_followers(
          await deriveChannelID(channelKey),
          head,
          json,
          viewer,
        ),
      ) as { problems: string[]; held: boolean }
      // As `audit_followers` marks a held list.
      if (picked.freshness === 'held') {
        audit.held = true
        audit.problems = audit.problems.filter((p) => p !== 'you')
      }
      return JSON.stringify(audit)
    },

    fetchFollowerCount: async (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
    ) => {
      const bytes = getCurrentWorld().objects.get(
        fakeObjectID(itemURL) ?? '',
      )?.bytes
      if (!bytes) throw new Error(`Object not found: ${itemURL}`)
      return (
        channel_open_follower_count(
          channelKey,
          author,
          new TextDecoder().decode(bytes),
        ) ?? null
      )
    },

    resolveConversationsUrl: async (channelKey: Uint8Array) => {
      const picked = pickConversationsURL(channelKey)
      if (picked.kind === 'unknown') throw new Error('nobody answered')
      if (picked.kind !== 'url') return null
      return { url: picked.url, held: picked.freshness === 'held' }
    },

    fetchConversations: async (
      channelKey: Uint8Array,
      author: string,
      itemURL: string,
    ) => {
      const world = getCurrentWorld()
      const id = fakeObjectID(itemURL) ?? ''
      const bytes = world.objects.get(id)?.bytes
      if (!bytes) throw new Error(`Object not found: ${itemURL}`)
      return channel_open(
        channelKey,
        'conversations',
        author,
        new TextDecoder().decode(bytes),
      )
    },
  }
}

/** The did a channel sealed by `appKeyHex` is signed by — what every read of it must be
 *  checked against. */
export async function didOf(appKeyHex: string): Promise<string> {
  await ensureWasm()
  const seed = derive_did_dht_seed(Uint8Array.fromHex(appKeyHex))
  return `did:dht:${pkarr_public_key(seed)}`
}

/** `didOf`, for a caller that knows the wasm is already up — the int tier's setup brings
 *  it up before any test runs, which is what lets an account have its did as it is made. */
export function didOfSync(appKeyHex: string): string {
  const seed = derive_did_dht_seed(Uint8Array.fromHex(appKeyHex))
  return `did:dht:${pkarr_public_key(seed)}`
}

/** Seal a payload as a channel's author would — the real object format and the author's
 *  real signature, so a test that plants a manifest in the doc plants what a publish by
 *  that author would have left there. */
export function sealAsAuthor(
  authorAppKeyHex: string,
  channelKey: Uint8Array,
  payload: string,
): string {
  return channel_seal(authorAppKeyHex, channelKey, 'manifest', payload)
}

/** Publish a channel's conversations the way its author's Curator would, signed by that
 *  author. Sealed for real, like the counts — only Sia and pkarr are faked. */
export function publishFakeConversations(
  authorAppKeyHex: string,
  channelKey: Uint8Array,
  conversations: Record<string, unknown>,
): void {
  const world = getCurrentWorld()
  const id = world.nextObjectID()
  world.objects.set(id, {
    id,
    bytes: new TextEncoder().encode(
      channel_seal(
        authorAppKeyHex,
        channelKey,
        'conversations',
        JSON.stringify(conversations),
      ),
    ),
    createdAt: new Date(),
    metadata: '',
  })
  world.pkarr.set(`cnv-${fakePublicKey(channelKey)}`, [
    { name: '_v0', value: fakeShareURL(id) },
  ])
}

/** Publish a channel's counts the way its author's Curator would, so a test can read
 *  them back through the path a screen uses. Sealed and signed for real, by the author whose
 *  AppKey is passed — only Sia and pkarr are faked.
 *
 *  `followers`, when given, is a private channel's: the count goes in the head and the
 *  tallies are sealed for members only. */
/** Take a channel's conversations pointer off the DHT, leaving the object: what an author
 *  offline past the pointer's expiry leaves. */
export function expireFakeConversations(channelKey: Uint8Array): void {
  getCurrentWorld().pkarr.delete(conversationsKeyFor(channelKey))
}

/** Take a channel's tallies pointer off the DHT, leaving the object: what an author offline
 *  past the pointer's expiry leaves. */
export function expireFakeTallies(channelKey: Uint8Array): void {
  getCurrentWorld().pkarr.delete(talliesKeyFor(channelKey))
}

export function publishFakeTallies(
  authorAppKeyHex: string,
  channelKey: Uint8Array,
  tallies: Record<string, unknown>,
  followers?: number,
): void {
  const world = getCurrentWorld()
  const id = world.nextObjectID()
  sealedTallies.set(id, JSON.stringify(tallies))
  world.objects.set(id, {
    id,
    bytes: new TextEncoder().encode(
      followers === undefined
        ? channel_seal(
            authorAppKeyHex,
            channelKey,
            'tallies',
            JSON.stringify(tallies),
          )
        : channel_seal_tallies(
            authorAppKeyHex,
            channelKey,
            JSON.stringify(tallies),
            followers,
          ),
    ),
    createdAt: new Date(),
    metadata: '',
  })
  world.pkarr.set(`eng-${fakePublicKey(channelKey)}`, [
    { name: '_e0', value: fakeShareURL(id) },
  ])
}

/** Publish an identity's public directory the way its Curator would, so a test can read
 *  it back through the path a visitor uses: an unencrypted Sia blob, pointed at by a
 *  chunked `_dir` record under the did:dht key.
 *
 *  Unencrypted for real, because the directory IS public-by-capability — the Sia share
 *  URL's own fragment is the only key, and that URL is what the pkarr record hands out.
 *  Only Sia and pkarr are faked. */
export async function publishFakeDirectory(
  didDht: string,
  doc: Record<string, unknown>,
): Promise<void> {
  await ensureWasm()
  const world = getCurrentWorld()
  const id = world.nextObjectID()
  world.objects.set(id, {
    id,
    bytes: new TextEncoder().encode(JSON.stringify(doc)),
    createdAt: new Date(),
    metadata: '',
  })
  // Chunked by the REAL Rust splitter, for the same reason the pkarr fake rejoins with
  // it: the record naming is a contract with whoever reads it, and a hand-written `_dir0`
  // would be a second definition of that convention living in a test.
  world.pkarr.set(
    keyOf(didDht),
    JSON.parse(pkarr_chunk_txt('_dir', fakeShareURL(id))) as FakeTxt[],
  )
}

/** Take a channel's locator off the DHT, the way propagation lag looks to a reader who
 *  asks too early: the pointer simply is not there. The manifest object is untouched. */
export function unpublishFakeLocator(channelKey: Uint8Array): void {
  getCurrentWorld().pkarr.delete(locatorKeyFor(channelKey))
}

/** Take an identity's directory off the DHT, the way losing the record would. Leaves the
 *  blob in place: what a visitor cannot do is FIND it. */
export function unpublishFakeDirectory(didDht: string): void {
  getCurrentWorld().pkarr.delete(keyOf(didDht))
}

/** Keys whose lookup reaches nobody: production's `pkarr_resolve` rejects when no relay
 *  or node answered, so the fake must be able to as well, or every caller's handling of it
 *  goes untested. Cleared by `resetAllStores`. */
export const fakeUnansweredKeys = new Set<string>()

/** Make a did:dht's lookup reach nobody, the way an unreachable relay looks to a reader. */
export function unanswerFakeKey(didDht: string): void {
  fakeUnansweredKeys.add(keyOf(didDht))
}

/** The pkarr key a did:dht names, which is the did with its method prefix taken off. */
function keyOf(didDht: string): string {
  return didDht.startsWith('did:dht:')
    ? didDht.slice('did:dht:'.length)
    : didDht
}

export function fakePkarrModule() {
  // The REAL chunking, from Rust, not a copy. What's faked here is the network; the
  // record format is a contract with whatever published it, and a fake that split or
  // rejoined differently would let a test pass over data no production reader could read.
  const chunkForTxt = async (
    prefix: string,
    value: string,
  ): Promise<FakeTxt[]> => {
    await ensureWasm()
    return JSON.parse(pkarr_chunk_txt(prefix, value)) as FakeTxt[]
  }
  const reassembleTxt = async (
    records: FakeTxt[],
    prefix: string,
  ): Promise<string> => {
    await ensureWasm()
    return pkarr_rejoin_txt(JSON.stringify(records), prefix)
  }
  // The REAL key derivation, as the chunking above is: a channel object's head is signed
  // by its author's did:dht key and checked against the did every reader names, so a did a
  // fake made up would never match the signature a real seal carries. Only the network is
  // faked.
  const identityFromSeed = async (seed: Uint8Array) => {
    await ensureWasm()
    return { publicKey: pkarr_public_key(seed) }
  }
  return {
    chunkForTxt,
    reassembleTxt,
    identityFromSeed,
    // Publish is keyed by SEED now, not by a keypair object — the signing key never
    // leaves Rust, so the seed is what crosses every boundary.
    publishRecords: async (seed: Uint8Array, records: FakeTxt[]) => {
      const { publicKey } = await identityFromSeed(seed)
      getCurrentWorld().pkarr.set(publicKey, records)
    },
    resolveDidDht: async (didOrKey: string) => {
      const key = didOrKey.startsWith('did:dht:')
        ? didOrKey.slice('did:dht:'.length)
        : didOrKey
      if (fakeUnansweredKeys.has(key)) {
        throw new Error(`${didOrKey}: nobody answered`)
      }
      return getCurrentWorld().pkarr.get(key) ?? []
    },
    // The did the AppKey really derives — through its own seed, as production's does.
    deriveDidDht: async (appKeyBytes: Uint8Array) => {
      await ensureWasm()
      const { publicKey } = await identityFromSeed(
        derive_did_dht_seed(appKeyBytes),
      )
      return { did: `did:dht:${publicKey}`, publicKey }
    },
  }
}

// ---------------------------------------------------------------------------
// lib/visit replacement
// ---------------------------------------------------------------------------

// Reading somebody. The reading is faked — the fake world's packets and objects stand in
// for the DHT and Sia — and the rule is Rust's: `directory_record_from` makes the record
// exactly as `pin_curator::look_up_person` does. What is mirrored here is only the glue
// around it, as `look_up_person` has it: this identity is never read, nobody answering is
// unreachable, a packet naming no directory is absent, a blob that will not download is
// unreachable, an unchanged record is not written again, and a miss with a record held
// answers that record, held. A visit is the same read plus a person sighting.
async function fakeLookUpPerson(appKeyHex: string, did: string) {
  await ensureWasm()
  const own = `did:dht:${pkarr_public_key(
    derive_did_dht_seed(hexToBytes(appKeyHex)),
  )}`
  if (did === own) {
    return {
      kind: 'unreachable',
      reason: 'this identity is not read over the network',
    }
  }
  const rkey = `${directory_collection()}/${did}`
  const missed = (miss: Record<string, unknown>) => {
    const held = fakeDocStore.get(rkey)
    return held
      ? {
          kind: 'read',
          record: JSON.parse(new TextDecoder().decode(held)),
          freshness: 'held',
        }
      : miss
  }
  const key = keyOf(did)
  if (fakeUnansweredKeys.has(key)) {
    return missed({ kind: 'unreachable', reason: `${did}: nobody answered` })
  }
  const world = getCurrentWorld()
  const txt = JSON.stringify(world.pkarr.get(key) ?? [])
  const url = pkarr_rejoin_txt(txt, '_dir')
  if (!url) return missed({ kind: 'absent' })
  const id = fakeObjectID(url)
  const object = id ? world.objects.get(id) : undefined
  if (!object) {
    return missed({
      kind: 'unreachable',
      reason: `${did}: directory: not found`,
    })
  }
  const made = directory_record_from(
    txt,
    new TextDecoder().decode(object.bytes),
    new Date().toISOString(),
  )
  if (!made) return missed({ kind: 'absent' })
  const record = JSON.parse(made)
  const held = fakeDocStore.get(rkey)
  const substance = (r: Record<string, unknown>) =>
    JSON.stringify({ ...r, seenAt: '' })
  if (
    !held ||
    substance(JSON.parse(new TextDecoder().decode(held))) !== substance(record)
  ) {
    await fakeDocsModule().putRecord(
      directory_collection(),
      did,
      new TextEncoder().encode(made),
    )
  }
  return { kind: 'read', record, freshness: 'fresh' }
}

/** What `did`'s directory, read now from the fake world, says about one channel, as
 *  `pin_curator::discover::listed_now` reads it from the DHT and Sia: not read when nobody
 *  answers, nothing is published or the blob will not download. */
function fakeListedNow(
  did: string,
  channelID: string,
): 'lists' | 'omits' | 'notRead' {
  const key = keyOf(did)
  if (fakeUnansweredKeys.has(key)) return 'notRead'
  const world = getCurrentWorld()
  const url = pkarr_rejoin_txt(
    JSON.stringify(world.pkarr.get(key) ?? []),
    '_dir',
  )
  if (!url) return 'notRead'
  const object = world.objects.get(fakeObjectID(url) ?? '')
  if (!object) return 'notRead'
  try {
    const directory = JSON.parse(new TextDecoder().decode(object.bytes)) as {
      channels?: { channelID?: string; key?: string }[]
    }
    return directory.channels?.some((c) => c.channelID === channelID && c.key)
      ? 'lists'
      : 'omits'
  } catch {
    return 'notRead'
  }
}

export function fakeVisitModule() {
  return {
    lookUpPerson: fakeLookUpPerson,
    visitPerson: async (appKeyHex: string, did: string) => {
      const visit = await fakeLookUpPerson(appKeyHex, did)
      if (visit.kind === 'read') {
        const seen = person_sighting_after(
          heldSighting(sighting_person_rkey(did)),
          new Date().toISOString(),
        )
        if (seen) await putSighting(sighting_person_rkey(did), seen)
      }
      return visit
    },

    // The reading over the fake world, through the fake channel round-trip; what the visit
    // records is Rust's own rule (`channel_sighting_after`).
    visitChannel: async (
      appKeyHex: string,
      channelKeyB64: string,
      author: string,
    ) => {
      await ensureWasm()
      const { channelKeyFromBase64 } = await import('../core/crypto')
      const channelKey = channelKeyFromBase64(channelKeyB64)
      const own = `did:dht:${pkarr_public_key(
        derive_did_dht_seed(hexToBytes(appKeyHex)),
      )}`
      const channelID = channel_id(channelKey)
      const world = getCurrentWorld()
      const rkey = sighting_channel_rkey(channelID)
      const now = new Date().toISOString()
      const heldJson = heldSighting(rkey)
      const held = heldJson
        ? (JSON.parse(heldJson) as {
            manifestURL?: string
            conversationsURL?: string
          })
        : undefined
      // The order Rust reads by (`pin_curator::ladder::decide`): the pointer, then the URL
      // this identity read last.
      const pick = (
        key: string,
        prefix: string,
        heldURL: string | undefined,
      ):
        | { kind: 'url'; url: string; freshness: 'fresh' | 'held' }
        | { kind: 'deleted' }
        | { kind: 'absent' }
        | { kind: 'unknown' } => {
        const answered = !fakeUnansweredKeys.has(key)
        const named = answered
          ? world.pkarr.get(key)?.find((r) => r.name === prefix)?.value
          : undefined
        return JSON.parse(ladder_decide(answered, named, heldURL))
      }
      // A read that opened nothing, judged and recorded by Rust's rule
      // (`pin_curator::sightings::visit_miss`), answering why it is gone if it is.
      const miss = async (
        pointer: 'deleted' | 'current' | 'absent' | 'unknown',
        directory: 'lists' | 'omits' | 'notRead',
        objectMissing: boolean,
      ): Promise<string | null> => {
        const out = JSON.parse(
          channel_visit_miss(
            heldSighting(rkey),
            pointer,
            directory,
            objectMissing,
            now,
          ),
        ) as { gone: string | null; sighting: unknown }
        if (out.sighting) await putSighting(rkey, JSON.stringify(out.sighting))
        return out.gone
      }
      // The pointer alone first, as `visit_channel` reads it, then the URL read last.
      const locatorKey = locatorKeyFor(channelKey)
      let manifestPick = pick(locatorKey, '_c0', undefined)
      if (manifestPick.kind === 'deleted') {
        await miss('deleted', 'notRead', false)
        return { kind: 'gone', why: 'deleted' }
      }
      if (manifestPick.kind === 'absent' || manifestPick.kind === 'unknown') {
        const why = await miss(
          manifestPick.kind,
          manifestPick.kind === 'absent'
            ? fakeListedNow(author, channelID)
            : 'notRead',
          false,
        )
        if (why) return { kind: 'gone', why }
        manifestPick = pick(locatorKey, '_c0', held?.manifestURL)
        if (manifestPick.kind === 'unknown') {
          return {
            kind: 'unreachable',
            reason: `${channelID}: nobody answered`,
          }
        }
        if (manifestPick.kind !== 'url') return { kind: 'absent' }
      }
      const { url: manifestURL, freshness } = manifestPick
      const bytes = world.objects.get(fakeObjectID(manifestURL) ?? '')?.bytes
      if (!bytes) {
        // A current pointer names a current object, so that object missing counts; a held
        // URL never does.
        if (freshness === 'fresh') {
          const why = await miss('current', 'notRead', true)
          if (why) return { kind: 'gone', why }
        }
        const [, readGone] = channel_read_errors()
        return { kind: 'unreachable', reason: `${readGone}: ${manifestURL}` }
      }
      const blob = new TextDecoder().decode(bytes)
      const locator = fakeChannelLocatorNativeModule()
      let manifestJson: string | undefined
      try {
        manifestJson = await channel_open_blob(
          channelKey,
          author,
          blob,
          undefined,
        )
      } catch (err) {
        const text = String(err)
        const keyNotHeld =
          text.includes('no read key for epoch') ||
          text.includes('no content key held')
        if (!keyNotHeld) return { kind: 'unreachable', reason: text }
      }
      if (manifestJson === undefined) {
        if (fakeDocStore.has(`${membership_collection()}/${channelID}`)) {
          return { kind: 'opening' }
        }
        const profile = channel_open_profile(channelKey, author, blob) ?? null
        if (!profile) return { kind: 'notInvited' }
        const seen = channel_sighting_after(
          heldJson,
          channelKey,
          author,
          own,
          undefined,
          undefined,
          undefined,
          undefined,
          undefined,
          profile,
          now,
          freshness === 'fresh',
        )
        if (seen) await putSighting(rkey, seen)
        return {
          kind: 'membersOnly',
          profile: JSON.parse(profile),
          freshness,
        }
      }
      let conversationsJson: string | undefined
      let conversationsURL: string | undefined
      try {
        conversationsURL = (await locator.resolveConversationsUrl(channelKey))
          ?.url
        conversationsJson = conversationsURL
          ? await locator.fetchConversations(
              channelKey,
              author,
              conversationsURL,
            )
          : '{}'
      } catch {
        conversationsJson = undefined
      }
      let talliesJson: string | undefined
      let talliesURL: string | undefined
      try {
        const at = await locator.resolveTalliesUrl(channelKey)
        talliesURL = at?.url
        talliesJson = at
          ? await locator.fetchTallies(channelKey, author, at.url)
          : '{}'
      } catch {
        talliesJson = undefined
        talliesURL = undefined
      }
      if (author !== own) {
        const seen = channel_sighting_after(
          heldJson,
          channelKey,
          author,
          own,
          manifestJson,
          manifestURL,
          conversationsJson,
          conversationsURL,
          talliesURL,
          undefined,
          now,
          freshness === 'fresh',
        )
        if (seen) await putSighting(rkey, seen)
      }
      return {
        kind: 'read',
        manifest: JSON.parse(manifestJson),
        tallies: talliesJson === undefined ? null : JSON.parse(talliesJson),
        conversations:
          conversationsJson === undefined
            ? null
            : JSON.parse(conversationsJson),
        freshness,
      }
    },
  }
}

/** A sighting the fake doc holds, as JSON. */
type Picked =
  | { kind: 'url'; url: string; freshness: 'fresh' | 'held' }
  | { kind: 'deleted' }
  | { kind: 'absent' }
  | { kind: 'unknown' }

/** A channel's manifest URL by Rust's order (`pin_curator::ladder::decide`): the pointer,
 *  then the URL this identity holds for it — the pull mark's, else the sighting's, as
 *  `ladder::held_manifest_url` reads them. */
function pickManifestURL(channelKey: Uint8Array): Picked {
  const key = locatorKeyFor(channelKey)
  const answered = !fakeUnansweredKeys.has(key)
  const named = answered
    ? getCurrentWorld()
        .pkarr.get(key)
        ?.find((r) => r.name === '_c0')?.value
    : undefined
  const channelID = channel_id(channelKey)
  const mark = fakeDocStore.get(`pull/${channelID}`)
  const pulled = mark
    ? (JSON.parse(new TextDecoder().decode(mark)) as { url?: string }).url
    : undefined
  const sighting = heldSighting(sighting_channel_rkey(channelID))
  const held =
    pulled ??
    (sighting
      ? (JSON.parse(sighting) as { manifestURL?: string }).manifestURL
      : undefined)
  return JSON.parse(ladder_decide(answered, named, held)) as Picked
}

/** A channel's tallies URL by the same order (`pin_curator::locate_tallies`): the pointer,
 *  then the pull loop's tally mark, then the sighting's. */
function pickTalliesURL(channelKey: Uint8Array): Picked {
  const key = talliesKeyFor(channelKey)
  const answered = !fakeUnansweredKeys.has(key)
  const named = answered
    ? getCurrentWorld()
        .pkarr.get(key)
        ?.find((r) => r.name === '_e0')?.value
    : undefined
  const channelID = channel_id(channelKey)
  const mark = fakeDocStore.get(`tally-pull/${channelID}`)
  const pulled = mark
    ? (JSON.parse(new TextDecoder().decode(mark)) as { url?: string }).url
    : undefined
  const sighting = heldSighting(sighting_channel_rkey(channelID))
  const held =
    pulled ??
    (sighting
      ? (JSON.parse(sighting) as { talliesURL?: string }).talliesURL
      : undefined)
  return JSON.parse(ladder_decide(answered, named, held)) as Picked
}

/** A channel's conversations URL by the same order (`pin_curator::locate_conversations`):
 *  the pointer, then the sighting's. */
function pickConversationsURL(channelKey: Uint8Array): Picked {
  const key = conversationsKeyFor(channelKey)
  const answered = !fakeUnansweredKeys.has(key)
  const named = answered
    ? getCurrentWorld()
        .pkarr.get(key)
        ?.find((r) => r.name === '_v0')?.value
    : undefined
  const sighting = heldSighting(sighting_channel_rkey(channel_id(channelKey)))
  const held = sighting
    ? (JSON.parse(sighting) as { conversationsURL?: string }).conversationsURL
    : undefined
  return JSON.parse(ladder_decide(answered, named, held)) as Picked
}

function heldSighting(rkey: string): string | undefined {
  const held = fakeDocStore.get(`${sighting_collection()}/${rkey}`)
  return held ? new TextDecoder().decode(held) : undefined
}

async function putSighting(rkey: string, json: string): Promise<void> {
  await fakeDocsModule().putRecord(
    sighting_collection(),
    rkey,
    new TextEncoder().encode(json),
  )
}

function hexToBytes(hex: string): Uint8Array {
  return new Uint8Array((hex.match(/../g) ?? []).map((b) => parseInt(b, 16)))
}

// ---------------------------------------------------------------------------
// lib/docs replacement
// ---------------------------------------------------------------------------

// The doc engine is Rust (pin-core wasm / the native Curator), and opening it binds
// a real iroh endpoint — which no integration test should be doing. This stands in
// with a plain map, which is all the record layer is from the app's side: put, get,
// delete, list by collection prefix.
//
// Shared rather than re-declared per test file because publish state now rides the
// doc, so ANY test that publishes a channel goes through here. The store is module
// -level so a test can reset it between cases.
// Exported so a test can inspect or seed what the app wrote — the doc is a record
// store, and asserting on records is most of what these tests are for.
export const fakeDocStore = new Map<string, Uint8Array>()

/** Who's watching the fake doc for changes. */
type DocChange = { collection: string; rkey: string; kind: string }
const docWatchers = new Set<(change: DocChange) => void>()

/** The AppKey the fake engine was opened with — the real engines keep theirs, so the
 *  Curator's API acts as the identity it was opened for, never one a caller names. */
let fakeEngineAppKey: string | null = null

export function fakeDocsModule() {
  // A write ANNOUNCES itself, as it does in both real engines. The fake used to return
  // an unsubscribe and never call anything, which made every consumer of the change feed
  // untestable — and that feed is precisely the machinery that turned out to be dead on
  // desktop for two weeks without a test able to notice.
  const announce = (collection: string, rkey: string, kind: string) => {
    for (const watcher of [...docWatchers]) watcher({ collection, rkey, kind })
  }

  return {
    openDocs: async (appKeyHex: string) => {
      fakeEngineAppKey = appKeyHex
      return 'fake-namespace'
    },
    putRecord: async (collection: string, rkey: string, value: Uint8Array) => {
      fakeDocStore.set(`${collection}/${rkey}`, value)
      announce(collection, rkey, 'insert-local')
    },
    getRecord: async (collection: string, rkey: string) =>
      fakeDocStore.get(`${collection}/${rkey}`),
    deleteRecord: async (collection: string, rkey: string) => {
      fakeDocStore.delete(`${collection}/${rkey}`)
      announce(collection, rkey, 'insert-local')
    },
    listRecords: async (collection: string) =>
      [...fakeDocStore.keys()]
        .filter((k) => k.startsWith(`${collection}/`))
        .map((k) => k.slice(collection.length + 1)),
    // Splits — and skips what it can't split — the way `pin_derive::RecordKey` does
    // in both real engines, so the fake can't behave better than production.
    listAll: async () =>
      [...fakeDocStore.keys()].flatMap((k) => {
        const i = k.indexOf('/')
        if (i <= 0 || i === k.length - 1) return []
        return [{ collection: k.slice(0, i), rkey: k.slice(i + 1) }]
      }),
    // The rule `lib/docs` exports, spelled here because a mock factory must not import the
    // module it replaces. Without it every consumer that filters the feed threw, and that
    // path went untested.
    isRemoteChange: (kind: string) =>
      kind === 'insert-remote' || kind === 'content-ready',
    subscribeDocChanges: (onChange: (change: DocChange) => void) => {
      docWatchers.add(onChange)
      return () => docWatchers.delete(onChange)
    },
    startPullLoop: async () => {},
  }
}

// ---------------------------------------------------------------------------
// lib/api replacement
// ---------------------------------------------------------------------------

// The Curator's API played against the map, through the Curator's own rules: a command is
// planned by `pin_curator::api::plan_over` and its writes applied here, and a read is
// answered by `read_over`, over the records the map holds. The fake decides nothing.

/** The settings records the map holds, and whether it is marked restored. */
async function heldSettings(also: readonly string[] = []) {
  await ensureWasm()
  const collections = new Set([
    ...curator_read_collections('{"read":"settings"}'),
    ...also,
  ])
  const entries: { collection: string; rkey: string; value: string }[] = []
  let restored = false
  for (const [key, value] of fakeDocStore) {
    const i = key.indexOf('/')
    const collection = key.slice(0, i)
    if (collection === 'restored') restored = true
    else if (collections.has(collection))
      entries.push({
        collection,
        rkey: key.slice(i + 1),
        value: new TextDecoder().decode(value),
      })
  }
  return { entries: JSON.stringify(entries), restored }
}

function fakeAppKey(): string {
  if (!fakeEngineAppKey)
    throw new Error('pin-core not initialized (call open first)')
  return fakeEngineAppKey
}

/** `lib/api`'s refusal, spelled here because a mock factory must not import the module it
 *  replaces. */
class FakeCuratorError extends Error {
  readonly kind: string
  constructor(kind: string, message: string) {
    super(message)
    this.kind = kind
  }
}

/** The staging store's stand-in: the files staged in this process, by staged id, and the
 *  device they are staged on. Bytes kept whole, since nothing here uploads them. */
export const fakeStaged = new Map<string, Uint8Array>()
export const FAKE_STAGING_DEVICE = 'f'.repeat(32)

/** The upload registry's stand-in (`pin_curator::uploads`): what each finished upload made,
 *  until a post names it or it is abandoned. Its objects go into the fake world, so a post
 *  naming them renders. */
export const fakeUploads = new Map<
  string,
  {
    url: string
    mimeType: string
    filename?: string
    byteSize: number
    contentHash: string
    objectID: string
  }[]
>()
/** Object ids an abandoned upload deleted. */
export const fakeAbandoned: string[] = []
const uploadsInFlight = new Set<string>()
const abandonedInFlight = new Set<string>()
let uploadHold: (() => Promise<void>) | null = null

/** Hold every upload part-way — after it has reported progress, before it answers — until
 *  `hold` resolves; null lets them through. */
export function holdFakeUploads(hold: (() => Promise<void>) | null): void {
  uploadHold = hold
}

function deleteAbandoned(made: { objectID: string }[]) {
  for (const a of made) {
    getCurrentWorld().objects.delete(a.objectID)
    fakeAbandoned.push(a.objectID)
  }
}

/** The finished uploads a command names, as `api::local_for` gathers them. */
function named_uploads(command: unknown): Record<string, unknown> {
  const files = (command as { files?: { from?: string; uploadID?: string }[] })
    .files
  const out: Record<string, unknown> = {}
  for (const f of files ?? []) {
    if (f.from !== 'uploaded' || !f.uploadID) continue
    const made = fakeUploads.get(f.uploadID)
    if (made) out[f.uploadID] = made
  }
  return out
}

export function fakeApiModule() {
  const docs = fakeDocsModule()
  const call = async (command: unknown, id: string = crypto.randomUUID()) => {
    const held = await heldSettings()
    // The record a cancel names, as `api::local_for` reads it.
    const named = (command as { verb?: string; commandID?: string }).commandID
    const pending =
      (command as { verb?: string }).verb === 'cancel' && named
        ? fakeDocStore.get(`pending/${named};`)
        : undefined
    const planned = JSON.parse(
      api_plan_over(
        fakeAppKey(),
        JSON.stringify({ id, command }),
        held.entries,
        held.restored,
        FAKE_STAGING_DEVICE,
        [...fakeStaged.keys()],
        pending ? new TextDecoder().decode(pending) : undefined,
        JSON.stringify(named_uploads(command)),
        new Date().toISOString(),
      ),
    ) as {
      answer: { ok?: unknown; error?: unknown }
      writes: (
        | { op: 'put'; collection: string; rkey: string; value: string }
        | { op: 'create'; collection: string; rkey: string; value: string }
        | { op: 'delete'; collection: string; rkey: string }
        | { op: 'cancel'; collection: string; rkey: string }
      )[]
    }
    for (const w of planned.writes) {
      if (w.op === 'delete') {
        await docs.deleteRecord(w.collection, w.rkey)
        continue
      }
      if (w.op === 'cancel') {
        // Marked as it is when applied, by the Curator's own rule.
        const raw = fakeDocStore.get(`${w.collection}/${w.rkey}`)
        const marked = raw && pending_cancelled(new TextDecoder().decode(raw))
        if (marked)
          await docs.putRecord(
            w.collection,
            w.rkey,
            new TextEncoder().encode(marked),
          )
        continue
      }
      // `create` writes only where nothing is held, as `api::run` does.
      if (w.op === 'create' && fakeDocStore.has(`${w.collection}/${w.rkey}`))
        continue
      await docs.putRecord(
        w.collection,
        w.rkey,
        new TextEncoder().encode(w.value),
      )
    }
    const { ok, error } = planned.answer
    // The record names them now, as `api::run` hands them over.
    if (!error)
      for (const id of Object.keys(named_uploads(command)))
        fakeUploads.delete(id)
    return error ? { error } : { ok }
  }
  return {
    call,
    discardStaged: async (stagedID: string) => {
      fakeStaged.delete(stagedID)
    },
    upload: async (
      uploadID: string,
      files: { stagedID: string; mimeType: string; filename?: string }[],
      onProgress?: (sent: number, expected: number) => void,
    ) => {
      await ensureWasm()
      const world = getCurrentWorld()
      const made = files.map((f, i) => {
        const bytes = fakeStaged.get(f.stagedID)
        if (!bytes) throw new Error(`no staged file ${f.stagedID}`)
        fakeStaged.delete(f.stagedID)
        const id = world.nextObjectID()
        world.objects.set(id, {
          id,
          bytes,
          createdAt: new Date(),
          metadata: '',
        })
        // One more expected than there are files, so a test can hold an upload part-way.
        onProgress?.(i + 1, files.length + 1)
        return {
          url: fakeShareURL(id),
          mimeType: f.mimeType,
          ...(f.filename ? { filename: f.filename } : {}),
          byteSize: bytes.length,
          contentHash: content_hash(bytes),
          objectID: id,
        }
      })
      uploadsInFlight.add(uploadID)
      await uploadHold?.()
      uploadsInFlight.delete(uploadID)
      // Given up on while going: what it made is deleted on landing, as Rust does.
      if (abandonedInFlight.delete(uploadID)) {
        deleteAbandoned(made)
        return { error: { kind: 'failed', message: 'abandoned' } }
      }
      fakeUploads.set(uploadID, made)
      return { ok: made }
    },
    abandonUpload: async (uploadID: string) => {
      if (uploadsInFlight.has(uploadID)) {
        abandonedInFlight.add(uploadID)
        return
      }
      const made = fakeUploads.get(uploadID)
      fakeUploads.delete(uploadID)
      deleteAbandoned(made ?? [])
    },
    stage: async (file: Blob) => {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const stagedID = Array.from(crypto.getRandomValues(new Uint8Array(16)))
        .map((b) => b.toString(16).padStart(2, '0'))
        .join('')
      fakeStaged.set(stagedID, bytes)
      return { ok: { stagedID, durable: true, size: bytes.length } }
    },
    STAGE_PIECE_BYTES: 4 * 1024 * 1024,
    CuratorError: FakeCuratorError,
    command: async (command: unknown) => {
      const answer = (await call(command)) as {
        ok?: unknown
        error?: { kind: string; message: string }
      }
      if (answer.error)
        throw new FakeCuratorError(answer.error.kind, answer.error.message)
      return answer.ok
    },
    read: async (request: unknown) => {
      // The pending read is answered over its own records, which the settings assembly
      // never sees.
      const held = await heldSettings(['pending'])
      return JSON.parse(
        api_read_over(
          fakeAppKey(),
          JSON.stringify(request),
          held.entries,
          held.restored,
        ),
      )
    },
    readCollections: async (request: unknown) => {
      await ensureWasm()
      return curator_read_collections(JSON.stringify(request))
    },
  }
}

// ---------------------------------------------------------------------------
// lib/gestures replacement
// ---------------------------------------------------------------------------

// A gesture is a command to the Curator, which reads and writes the doc the engine holds
// — and the engine is what this tier replaces with a map. So the command is played here
// against the map, through the Curator's own rules (`gesture_record`, exported from the
// same Rust `endorse` uses), never a copy of them: a held record that already says the
// same is left alone, and a rewrite keeps the moment it was made. Asking delivery and the
// directory to run is the one part with nothing to stand in for here.
export function fakeGesturesModule() {
  const docs = fakeDocsModule()
  return {
    endorseGesture: async (
      appKeyHex: string,
      kind: string,
      item: unknown,
      reference: string | null,
      now: string,
    ) => {
      await ensureWasm()
      const itemJson = JSON.stringify(item)
      const collection = endorse_collection()
      const rkey = gesture_rkey(kind, itemJson)
      const held = fakeDocStore.get(`${collection}/${rkey}`)
      const record = gesture_record(
        appKeyHex,
        kind,
        itemJson,
        reference ?? undefined,
        held ? new TextDecoder().decode(held) : undefined,
        now,
      )
      if (record === undefined) return false
      await docs.putRecord(collection, rkey, new TextEncoder().encode(record))
      return true
    },
    askAfterOwnAct: async () => {},
    commentCommand: async (appKeyHex: string, draft: unknown, now: string) => {
      await ensureWasm()
      const plan = JSON.parse(
        comment_plan(appKeyHex, JSON.stringify(draft), now),
      ) as {
        commentID: string
        writes: { collection: string; rkey: string; value: string }[]
      }
      for (const w of plan.writes) {
        await docs.putRecord(
          w.collection,
          w.rkey,
          new TextEncoder().encode(w.value),
        )
      }
      return plan.commentID
    },
    withdrawCommentCommand: async (
      appKeyHex: string,
      item: unknown,
      commentID: string,
    ) => {
      void appKeyHex
      await ensureWasm()
      const deletes = JSON.parse(
        comment_withdrawal_plan(JSON.stringify(item), commentID),
      ) as { collection: string; rkey: string }[]
      for (const d of deletes) await docs.deleteRecord(d.collection, d.rkey)
    },
    isOwnActCollection: async (collection: string) => {
      await ensureWasm()
      return (
        collection === endorse_collection() ||
        collection === comment_collection()
      )
    },
    withdrawGesture: async (appKeyHex: string, kind: string, item: unknown) => {
      void appKeyHex
      await ensureWasm()
      const collection = endorse_collection()
      await docs.deleteRecord(
        collection,
        gesture_rkey(kind, JSON.stringify(item)),
      )
    },
  }
}
