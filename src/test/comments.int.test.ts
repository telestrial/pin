// Comments as this identity holds them, from the frontend's side.
//
// Writing one is a Curator command, and what the Curator writes — signed, sealed, naming
// whose post it is — is tested in `pin_curator::pending`. What these cover is what the
// frontend still owns: finding a comment at its address, taking one back, and keeping one.

import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../lib/pkarr', async () =>
  (await import('./fakeModules')).fakePkarrModule(),
)
vi.mock('../lib/channelLocatorNative', async () =>
  (await import('./fakeModules')).fakeChannelLocatorNativeModule(),
)
vi.mock('../lib/docs', async () =>
  (await import('./fakeModules')).fakeDocsModule(),
)
vi.mock('../lib/gestures', async () =>
  (await import('./fakeModules')).fakeGesturesModule(),
)
vi.mock('../lib/api', async () =>
  (await import('./fakeModules')).fakeApiModule(),
)

import { command } from '../lib/api'
import { tallySubject } from '../lib/channelTallies'
import {
  bodyBytes,
  holdsComment,
  maxCommentAttachments,
  maxCommentBytes,
  pinInputForComment,
  pinInputForCommentFile,
  withdrawComment,
} from '../lib/comments'
import { listRecords, openDocs } from '../lib/docs'
import { endorsementRkey } from '../lib/engagement'
import { endorsedItemFor } from '../stores/pin'
import { fakeDocStore as docStore } from './fakeModules'
import { FAKE_APP_KEY_HEX, resetAllStores } from './setupFakeApp'

const ITEM = {
  channelID: 'chan-one',
  publishedAt: '2026-08-22T10:00:00.000Z',
  contentHash: 'bafkreiabc',
}

async function held() {
  const { comment_collection } = await import(
    '../../crates/pin-core/pkg/pin_core.js'
  )
  return listRecords(comment_collection())
}

async function sealMarks() {
  const { comment_seal_collection } = await import(
    '../../crates/pin-core/pkg/pin_core.js'
  )
  return listRecords(comment_seal_collection())
}

const FILE = {
  url: 'sia://shot#encryption_key=k',
  mimeType: 'image/png',
  filename: 'shot.png',
  byteSize: 1234,
  contentHash: 'bafkreishot',
}

/** One of this identity's comments, as the Curator writes it once its bytes are up: the
 *  Curator's own plan (`comment_plan`), applied to the doc. */
async function seedComment(
  item: typeof ITEM & { comment?: { actor: string; createdAt: string } },
  body: string,
  createdAt = '2026-08-22T12:00:00.000Z',
  sealChannel: string | null = null,
): Promise<string> {
  const { comment_plan } = await import('../../crates/pin-core/pkg/pin_core.js')
  const { putRecord } = await import('../lib/docs')
  const plan = JSON.parse(
    comment_plan(
      FAKE_APP_KEY_HEX,
      JSON.stringify({
        item,
        reference: null,
        postAuthor: null,
        body,
        attachments: [],
        facets: [],
        sealChannel,
        minted: [],
      }),
      createdAt,
    ),
  ) as {
    commentID: string
    writes: { collection: string; rkey: string; value: string }[]
  }
  for (const w of plan.writes)
    await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))
  return plan.commentID
}

describe('integration: taking a comment back', () => {
  beforeEach(async () => {
    resetAllStores()
    docStore.clear()
    await openDocs(FAKE_APP_KEY_HEX)
    // The Curator takes no command until this identity's doc is restored.
    await command({ verb: 'mark-restored' })
  })

  it('counts a body in bytes, not characters', async () => {
    // A composer counting characters would let through four times the bytes the receiver
    // allows, and the refusal would land at the Curator instead of in the form.
    expect(bodyBytes('abc')).toBe(3)
    expect(bodyBytes('é')).toBe(2)
    expect(bodyBytes('😀')).toBe(4)
    expect(await maxCommentBytes()).toBeGreaterThan(0)
    expect(await maxCommentAttachments()).toBeGreaterThan(0)
  })

  it('takes a comment back by deleting the record', async () => {
    const id = await seedComment(ITEM, 'regretted')
    expect(await holdsComment(ITEM, id)).toBe(true)

    await withdrawComment(FAKE_APP_KEY_HEX, ITEM, id)
    expect(await holdsComment(ITEM, id)).toBe(false)
    expect(await held()).toHaveLength(0)
  })

  it('takes the seal mark back with the comment', async () => {
    // Or the next pass would look for a comment to seal that nobody holds any more.
    const id = await seedComment(ITEM, 'between us', undefined, ITEM.channelID)
    expect(await sealMarks()).toHaveLength(1)

    await withdrawComment(FAKE_APP_KEY_HEX, ITEM, id)
    expect(await sealMarks()).toHaveLength(0)
  })

  it('finds a reply again at the address it was written to', async () => {
    // Written at one address and looked for at another is the bug class that made a like
    // and a pin share a key. Taking one back has to derive the subject the same way.
    const parent = {
      actor: 'did:dht:bob',
      createdAt: '2026-08-25T09:00:00.000Z',
    }
    const target = { ...ITEM, contentHash: 'sig-of-parent', comment: parent }
    const id = await seedComment(target, 'regretted')

    expect(await holdsComment(target, id)).toBe(true)
    await withdrawComment(FAKE_APP_KEY_HEX, target, id)
    expect(await holdsComment(target, id)).toBe(false)
    expect(await held()).toHaveLength(0)
  })

  it('leaves the others alone when one is taken back', async () => {
    const first = await seedComment(ITEM, 'kept', '2026-08-22T12:00:00.000Z')
    const second = await seedComment(
      ITEM,
      'withdrawn',
      '2026-08-22T13:00:00.000Z',
    )
    await withdrawComment(FAKE_APP_KEY_HEX, ITEM, second)

    expect(await holdsComment(ITEM, first)).toBe(true)
    expect(await holdsComment(ITEM, second)).toBe(false)
  })
})

describe('integration: keeping a comment', () => {
  beforeEach(() => {
    resetAllStores()
    docStore.clear()
  })

  const POST = { channelID: 'chan-one', publishedAt: ITEM.publishedAt }
  const NOW = '2026-08-24T12:00:00.000Z'
  const SAID = {
    kind: 'comment',
    actor: 'did:dht:bob',
    subject: 'sub',
    version: 'bafkreiabc',
    createdAt: '2026-08-22T12:00:00.000Z',
    sig: 'AAAA',
    body: 'worth keeping',
  }

  it('keeps one file of a comment as its own library pin', async () => {
    // The escape hatch for media that belongs to somebody else: a comment's files sit in
    // its author's scope and last as long as they pay for them, so taking custody is what
    // makes one outlive that.
    const input = pinInputForCommentFile(FILE, SAID, POST)
    expect(input.channel.channelID).toBe('library')
    expect(input.item.itemURL).toBe(FILE.url)
    expect(input.item.mimeType).toBe('image/png')
    expect(input.item.type).toBe('image')
    expect(input.item.contentHash).toBe(FILE.contentHash)
    // The bytes are already on Sia, so the id keys off the share URL — the object id in the
    // record names an object in the COMMENTER's scope and is no use here.
    expect(input.item.id).toBe(FILE.url)
    // And it says what it is a copy of: the post, the comment, and which file.
    expect(input.origin).toEqual({
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      commentActor: SAID.actor,
      commentCreatedAt: SAID.createdAt,
      commentFileHash: FILE.contentHash,
    })
  })

  it('does not let keeping a file claim custody of the comment', async () => {
    // The collision this exists to avoid: both pins name the same comment, so without the
    // file hash the endorsement published for one would be the other's. Keeping somebody's
    // picture alive is not standing behind their words.
    const file = pinInputForCommentFile(FILE, SAID, POST)
    expect(
      endorsedItemFor({ ...file, objectID: 'obj', pinnedAt: NOW }),
    ).toBeNull()

    // Where keeping the COMMENT still endorses the comment, as it did before.
    const words = pinInputForComment(
      { ...SAID, bodyURL: 'sia://body#encryption_key=k' },
      POST,
    )
    expect(words).not.toBeNull()
    const endorsed = endorsedItemFor({
      ...(words as NonNullable<typeof words>),
      objectID: 'obj',
      pinnedAt: NOW,
    })
    expect(endorsed?.comment).toEqual({
      actor: SAID.actor,
      createdAt: SAID.createdAt,
    })
  })

  it('offers nothing to keep until the author has minted the object', async () => {
    // A comment reads fine without one and offers no custody: there is nothing to take
    // custody OF until there is an address, and the words alone live in blobs that are
    // superseded on every write.
    expect(pinInputForComment(SAID, POST)).toBeNull()
  })

  it('keeps a comment as a library pin whose origin names it', async () => {
    const input = pinInputForComment(
      { ...SAID, bodyURL: 'sia://body#encryption_key=k' },
      POST,
    )
    expect(input?.channel.channelID).toBe('library')
    expect(input?.item.itemURL).toBe('sia://body#encryption_key=k')
    // The comment's own time, so a kept comment sorts where it was said.
    expect(input?.item.publishedAt).toBe(SAID.createdAt)
    // What makes it more than loose bytes: the post locates the channel doc its counts
    // live in, and the actor and time say which comment they are about.
    expect(input?.origin).toEqual({
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      commentActor: SAID.actor,
      commentCreatedAt: SAID.createdAt,
    })
  })

  it('reports a kept comment’s subject as the comment’s own', async () => {
    // Not the post's. A pin on a comment counts toward the comment, and the two subjects
    // come from different derivations entirely.
    const input = pinInputForComment(
      { ...SAID, bodyURL: 'sia://body#encryption_key=k' },
      POST,
    )
    const endorsed = endorsedItemFor({
      ...(input as NonNullable<typeof input>),
      objectID: 'obj1',
      attachmentObjectIDs: [],
      pinnedAt: SAID.createdAt,
    })
    expect(endorsed?.comment).toEqual({
      actor: SAID.actor,
      createdAt: SAID.createdAt,
    })
    expect(await tallySubject(endorsed as NonNullable<typeof endorsed>)).toBe(
      await commentSubjectOf(SAID.actor, SAID.createdAt),
    )
  })

  it('addresses an endorsement of a comment away from the post’s', async () => {
    // Same kind, same keyspace, different subject — so keeping a comment and keeping the
    // post it sits under are two records rather than one overwriting the other.
    const onComment = await endorsementRkey('pin', {
      channelID: POST.channelID,
      publishedAt: POST.publishedAt,
      comment: { actor: SAID.actor, createdAt: SAID.createdAt },
    })
    const onPost = await endorsementRkey('pin', POST)
    expect(onComment).not.toBe(onPost)
    expect(onComment.startsWith('pin:')).toBe(true)
  })
})

async function commentSubjectOf(actor: string, createdAt: string) {
  const { comment_subject } = await import(
    '../../crates/pin-core/pkg/pin_core.js'
  )
  return comment_subject(actor, createdAt)
}
