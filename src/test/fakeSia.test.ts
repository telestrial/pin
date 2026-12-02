// The `SiaClient` contract, exercised against the fake.
//
// Worth testing rather than assuming, because every integration test now depends on
// this fake being faithful: it is what stands in for Sia across the whole tier, so a
// wrong custody rule here would quietly validate broken behaviour everywhere else.
//
// The assertions are written against the SiaClient surface rather than the fake's
// internals, so they read as the contract any implementation owes — the fake today,
// and a real client if one is ever exercised here.

import { describe, expect, it } from 'vitest'
import { createFakeWorld, FakeSiaClient } from './fakeSia'
import { fakeObjectID, fakeShareURL } from './shareURL'

const ENCODER = new TextEncoder()
const DECODER = new TextDecoder()

function twoAccounts() {
  const world = createFakeWorld()
  return {
    world,
    alice: new FakeSiaClient('alice', world),
    bob: new FakeSiaClient('bob', world),
  }
}

describe('byte ops', () => {
  it('uploads to a plain descriptor and downloads the same bytes back', async () => {
    const { alice } = twoAccounts()
    const uploaded = await alice.uploadItem(ENCODER.encode('hello sia'))

    expect(uploaded.id).toBeTruthy()
    expect(uploaded.itemURL).toMatch(/^sia:\/\//)
    expect(uploaded.byteSize).toBe(9)
    // A real CIDv1 of the plaintext, so cache keys and drift detection behave as
    // they do live rather than against a placeholder.
    expect(uploaded.contentHash).toBeTruthy()

    const got = await alice.downloadItem(uploaded.itemURL)
    expect(DECODER.decode(got)).toBe('hello sia')
  })

  it('gives identical bytes the same content hash and different bytes a different one', async () => {
    const { alice } = twoAccounts()
    const a = await alice.uploadItem(ENCODER.encode('same'))
    const b = await alice.uploadItem(ENCODER.encode('same'))
    const c = await alice.uploadItem(ENCODER.encode('different'))

    expect(b.contentHash).toBe(a.contentHash)
    expect(c.contentHash).not.toBe(a.contentHash)
    // Same content, still separate objects with their own URLs.
    expect(b.id).not.toBe(a.id)
  })

  it('returns one descriptor per packed input, in order', async () => {
    const { alice } = twoAccounts()
    const out = await alice.uploadItemsPacked([
      ENCODER.encode('a'),
      ENCODER.encode('bb'),
      ENCODER.encode('ccc'),
    ])

    expect(out.map((o) => o.byteSize)).toEqual([1, 2, 3])
    expect(new Set(out.map((o) => o.id)).size).toBe(3)
  })

  it('reports shard progress when a callback is given', async () => {
    const { alice } = twoAccounts()
    let shards = 0
    await alice.uploadItem(ENCODER.encode('x'), () => {
      shards++
    })
    expect(shards).toBeGreaterThan(0)
  })

  it('rejects a malformed share URL', async () => {
    const { alice } = twoAccounts()
    await expect(alice.downloadItem('https://not-sia.test/x')).rejects.toThrow(
      /Bad share URL/,
    )
  })
})

// The property everything else rests on: a share URL is identity-agnostic, so
// possessing one is what grants access — not being the account that uploaded it.
describe('cross-account custody', () => {
  it("lets one account read another's URL without pinning it", async () => {
    const { world, alice, bob } = twoAccounts()
    const uploaded = await alice.uploadItem(ENCODER.encode("Alice's post"))

    const got = await bob.downloadItem(uploaded.itemURL)
    expect(DECODER.decode(got)).toBe("Alice's post")
    // Reading is not custody — nothing entered bob's scope.
    expect(world.scopeOf('bob').has(uploaded.id)).toBe(false)
  })

  it('resolves an object id without taking custody', async () => {
    const { world, alice, bob } = twoAccounts()
    const uploaded = await alice.uploadItem(new Uint8Array(10))

    expect(await bob.resolveObjectID(uploaded.itemURL)).toBe(uploaded.id)
    expect(world.scopeOf('bob').has(uploaded.id)).toBe(false)
  })

  it('rejects a URL whose object is gone', async () => {
    const { alice } = twoAccounts()
    const uploaded = await alice.uploadItem(ENCODER.encode('gone'))
    await alice.deleteObject(uploaded.id)
    await expect(alice.downloadItem(uploaded.itemURL)).rejects.toThrow(
      /Object not found/,
    )
  })
})

// What the repack scope and the slab inspector read.
describe('enumeration', () => {
  it('lists nothing for an empty scope', async () => {
    const { alice } = twoAccounts()
    expect(await alice.listPinnedObjects()).toEqual([])
  })

  it('lists only what the calling account holds, and stops once released', async () => {
    const { alice, bob } = twoAccounts()
    const first = await alice.uploadItem(new Uint8Array(100))
    await alice.uploadItem(new Uint8Array(200))
    await bob.uploadItem(new Uint8Array(9999))
    expect(await alice.listPinnedObjects()).toHaveLength(2)

    await alice.deleteObject(first.id)

    expect(await alice.listPinnedObjects()).toHaveLength(1)
    expect(await bob.listPinnedObjects()).toHaveLength(1)
  })

  it('reports an untagged object as carrying no metadata', async () => {
    const { alice } = twoAccounts()
    await alice.uploadItem(new TextEncoder().encode('plain'))

    const [info] = await alice.listPinnedObjects()
    expect(info.metadata).toBe('')
  })

  it('describes each held object with the slabs its byte total is summed from', async () => {
    const { alice } = twoAccounts()
    const uploaded = await alice.uploadItem(new Uint8Array(128))

    const [info] = await alice.listPinnedObjects()
    expect(info.id).toBe(uploaded.id)
    expect(Date.parse(info.createdAt)).not.toBeNaN()
    expect(info.slabs.reduce((n, s) => n + s.length, 0)).toBe(128)

    expect(await alice.getObjectSlabs(uploaded.id)).toMatchObject({
      id: uploaded.id,
    })
  })

  // Repack asks about references that may already be gone, so absence is an answer
  // rather than a failure.
  it('answers null for an object it does not hold', async () => {
    const { alice, bob } = twoAccounts()
    const uploaded = await alice.uploadItem(new Uint8Array(10))
    expect(await bob.getObjectSlabs(uploaded.id)).toBeNull()
    expect(await alice.getObjectSlabs('nonexistent')).toBeNull()
  })
})

// The shape the fake mints, pinned against what the SDK builds.
//
// Production stopped parsing share URLs when `snapshotObjectIsGone` went, so there is no
// longer a real parser for the tier above to exercise — which is what the deleted
// `shareURLIds.test.ts` existed to prove it was exercising. What survives that is the
// reason the shape was made faithful in the first place: the fake speaks this to ITSELF,
// across two modules, and a drift between the minting and the reading is invisible until
// something that looks unrelated breaks. A literal is the honest anchor now, since there
// is nothing real left to check it against.
describe('the fake share URL', () => {
  const ID = 'a'.repeat(64)

  it('puts the object id in the path, where real Sia puts it', () => {
    expect(fakeShareURL(ID)).toBe(`sia://fake/objects/${ID}/shared#k=${ID}`)
  })

  it('reads back what it minted', () => {
    expect(fakeObjectID(fakeShareURL(ID))).toBe(ID)
  })

  it('says nothing for a URL that is not one', () => {
    // Null is "this URL names no id", never "no such object".
    expect(fakeObjectID('sia://fake/nope')).toBeNull()
    expect(fakeObjectID('')).toBeNull()
  })
})

describe('identity', () => {
  it('gives each account a stable, distinct key', () => {
    const { alice, bob } = twoAccounts()
    expect(alice.appKeyPublicKey()).toBe('appkey-alice')
    expect(bob.appKeyPublicKey()).toBe('appkey-bob')
  })
})
