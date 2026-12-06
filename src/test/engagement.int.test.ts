// A like as a doc record: the signed fact a count is later folded from. Made by the `like`
// command, which the Curator plans (`pin_curator::api`), and which this tier's fake plans
// with the same Rust rule over its map.
//
// The properties worth locking are the ones that would fail quietly. A record has to
// VERIFY — through the real Rust verifier, not a fake one, because a fake that accepted
// anything would let this suite pass while every count in the network was forgeable. A
// subject that is not public has to carry no reference, since that absence is the whole of
// its privacy. And re-liking what is already liked has to cost nothing.

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import {
  endorsement_verify,
  engagement_subject,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { ChannelManifest } from '../core/types'
import {
  type EndorsedItem,
  listEndorsementRkeys,
  setLike,
} from '../lib/engagement'
import { useFeedStore } from '../stores/feed'
import { fakeDocStore as docStore } from './fakeModules'
import {
  createFakeApp,
  type FakeAccount,
  mountAs,
  resetAllStores,
  restoredAs,
} from './setupFakeApp'

const POST: EndorsedItem = {
  channelID: 'chan1',
  publishedAt: '2026-08-11T12:00:00.000Z',
  contentHash: 'bafkreibm6jg3ux5qumhcn2b3flc3tyu6dmlb4xa7u5bf44yegnrjhc4yeq',
}
const AUTHOR = 'did:dht:iyypk375c71qwjem5isiramudutoogo1t9gogz8f587sfkt9db4o'

const stored = (rkey: string) =>
  JSON.parse(new TextDecoder().decode(docStore.get(`endorse/${rkey}`)!))
const rkeys = () =>
  [...docStore.keys()]
    .filter((k) => k.startsWith('endorse/'))
    .map((k) => k.slice('endorse/'.length))
    .sort()

/** The channel as this identity knows it: on screen, with its author and tier. */
function known(visibility: 'public' | 'secret') {
  useFeedStore.setState({
    manifests: {
      [POST.channelID]: {
        version: 1,
        name: 'A channel',
        description: '',
        authorPubkey: 'ed25519:aa',
        authorDidDht: AUTHOR,
        publishedAt: POST.publishedAt,
        visibility,
        items: [],
      } as ChannelManifest,
    },
  })
}

describe('integration: a like is recorded in the doc', () => {
  let me: FakeAccount
  const like = (item: EndorsedItem, on = true) =>
    setLike(me.appKeyHex, item, on)

  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    me = createFakeApp().createAccount({ did: 'did:plc:me', handle: 'me.test' })
    mountAs(me)
    await restoredAs(me)
  })

  it('writes a record that verifies against the identity that signed it', async () => {
    expect(await like(POST)).toBe(true)
    const record = stored(rkeys()[0])

    // Through the real verifier. A count is only worth anything if a forgery fails here,
    // so the check this suite makes has to be the one the Curator's fold makes.
    expect(() => endorsement_verify(JSON.stringify(record))).not.toThrow()
    expect(record.kind).toBe('like')
    expect(record.subject).toBe(
      engagement_subject(POST.channelID, POST.publishedAt),
    )
    expect(record.version).toBe(POST.contentHash)
    expect(record.actor).toMatch(/^did:dht:/)

    // Paired on purpose: a verifier that always threw would satisfy the line below alone,
    // and one that never threw would satisfy the line above alone.
    record.subject = engagement_subject('chan1', '2026-08-11T13:00:00.000Z')
    expect(() => endorsement_verify(JSON.stringify(record))).toThrow()
  })

  it('names the author only for a post on a public channel', async () => {
    known('public')
    await like(POST)
    const withRef = stored(rkeys()[0])
    expect(withRef.ref).toEqual({
      didDht: AUTHOR,
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
    })
    // The reference has to hash to the subject it claims, or it is ignored — which is
    // what makes it safe to carry outside the signature.
    expect(() => endorsement_verify(JSON.stringify(withRef))).not.toThrow()

    docStore.clear()
    await restoredAs(me)
    known('secret')
    await like(POST)
    const bare = stored(rkeys()[0])
    // A subject that is not public is a countable token and nothing else. This absence is
    // the privacy: no channel named, no evidence the channel exists.
    expect(bare.ref).toBeUndefined()
    expect(JSON.stringify(bare)).not.toContain(POST.channelID)
  })

  it('does not rewrite an unchanged like, so liking again costs nothing', async () => {
    expect(await like(POST)).toBe(true)
    const first = stored(rkeys()[0])
    expect(await like(POST)).toBe(false)
    // Same signature and same timestamp: the like was made when it was made, and a
    // rewrite would both churn the doc and move the moment it claims.
    expect(stored(rkeys()[0])).toEqual(first)
  })

  it('adds a reference once the channel is known, without re-signing', async () => {
    // A like made before the channel's manifest had loaded names nothing; the reference
    // sits outside the signature precisely so it can be added later.
    await like(POST)
    const bare = stored(rkeys()[0])
    known('public')
    expect(await like(POST)).toBe(true)
    const upgraded = stored(rkeys()[0])
    expect(upgraded.ref.didDht).toBe(AUTHOR)
    // The IDENTICAL signature and moment: the signed content did not move.
    expect(upgraded.sig).toBe(bare.sig)
    expect(upgraded.createdAt).toBe(bare.createdAt)
  })

  it('rewrites a like whose version moved, keeping when it was made', async () => {
    await like(POST)
    const before = stored(rkeys()[0])
    await new Promise((r) => setTimeout(r, 5))

    const edited = { ...POST, contentHash: 'bafkreidifferentversion' }
    expect(await like(edited)).toBe(true)
    const after = stored(rkeys()[0])
    // Same record — the subject survives an edit deliberately — carrying the version it
    // is now made against, and still claiming the moment it was made.
    expect(rkeys()).toHaveLength(1)
    expect(after.version).toBe('bafkreidifferentversion')
    expect(after.sig).not.toBe(before.sig)
    expect(after.createdAt).toBe(before.createdAt)
  })

  it('takes a like back', async () => {
    await like(POST)
    expect(await listEndorsementRkeys(me.appKeyHex)).toHaveLength(1)
    await like(POST, false)
    expect(rkeys()).toEqual([])
  })

  it('gives a file its own subject, its reference checked against it', async () => {
    // Liking one file is not liking the post, so the file gets its own figure.
    known('public')
    const attachment = 'bafkreitheattachment'
    await like(POST)
    await like({ ...POST, contentHash: attachment, attachment })

    const postSubject = engagement_subject(POST.channelID, POST.publishedAt)
    const fileSubject = engagement_subject(
      POST.channelID,
      POST.publishedAt,
      attachment,
    )
    expect(fileSubject).not.toBe(postSubject)
    expect(rkeys()).toEqual(
      [`like:${postSubject}`, `like:${fileSubject}`].sort(),
    )

    const file = stored(`like:${fileSubject}`)
    expect(file.ref.attachment).toBe(attachment)
    expect(() => endorsement_verify(JSON.stringify(file))).not.toThrow()
    // Dropping the field would reinterpret a file's like as the whole post's.
    const asPost = { ...file, ref: { ...file.ref, attachment: undefined } }
    expect(() => endorsement_verify(JSON.stringify(asPost))).toThrow()
  })
})
