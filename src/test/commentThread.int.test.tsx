// The conversation a reader actually sees, and what saying something does.
//
// Driven through the component rather than the hooks, because the things worth locking are
// things a hook test can't see: that a channel which never turned comments on offers none
// at all, that what renders is what the AUTHOR published plus what this identity is saying,
// and what a comment hands the Curator. What the Curator then does with it — uploading,
// signing, sealing — is `pin_curator::pending`'s and tested there.

import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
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
  comment_collection,
  comment_plan,
  comment_subject,
  engagement_subject,
  sighting_channel_rkey,
  sighting_collection,
  tally_rkey,
  thread_rkey,
} from '../../crates/pin-core/pkg/pin_core.js'
import { CommentThread } from '../components/engagement/CommentThread'
import type { ChannelManifest } from '../core/types'
import { command } from '../lib/api'
import { isWithheld } from '../lib/channelConversations'
import { maxCommentBytes } from '../lib/comments'
import { deleteRecord, listRecords, openDocs, putRecord } from '../lib/docs'
import { useAuthStore } from '../stores/auth'
import { useComposeStore } from '../stores/compose'
import { useCuratorStore } from '../stores/curator'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { usePendingStore } from '../stores/pending'
import { fakeDocStore as docStore, fakeStaged } from './fakeModules'
import { createFakeApp, mountAs, resetAllStores } from './setupFakeApp'

const CHANNEL_ID = 'chan1'
const PUBLISHED_AT = '2026-08-22T12:00:00.000Z'
const ITEM = {
  channelID: CHANNEL_ID,
  publishedAt: PUBLISHED_AT,
  contentHash: 'bafkreiabc',
}

/** A manifest in the feed store, which is where the component reads whether this channel
 *  takes comments at all. */
function manifestSays(comments: boolean | undefined) {
  useFeedStore.setState({
    manifests: {
      [CHANNEL_ID]: {
        version: 1,
        name: 'A channel',
        description: '',
        authorPubkey: 'ed25519:aa',
        authorDidDht: 'did:dht:author',
        publishedAt: PUBLISHED_AT,
        visibility: 'public',
        comments,
        items: [],
      } as ChannelManifest,
    },
  })
}

/** What the Curator recorded when a page landed on this channel, which nothing reads: the
 *  feed store holds no manifest for it. */
function sighted(comments: boolean | undefined, visibility = 'public') {
  docStore.set(
    `${sighting_collection()}/${sighting_channel_rkey(CHANNEL_ID)}`,
    new TextEncoder().encode(
      JSON.stringify({
        channelKey: 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=',
        name: 'A channel',
        author: 'did:dht:author',
        visibility,
        comments,
        people: [{ did: 'did:dht:author', how: ['author'] }],
        lookedOn: '2026-10-21',
        daysVisited: 1,
      }),
    ),
  )
}

/** A file on a published comment, as the commenter's record carries it. */
type PublishedFile = {
  url: string
  mimeType: string
  filename: string
  byteSize: number
  contentHash: string
}

/** Put a conversation in the cache the way the Curator's loops would. */
function published(
  bodies: { actor: string; body: string; attachments?: PublishedFile[] }[],
  withheld: { id: string; createdAt: string }[] = [],
) {
  const subject = engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined)
  docStore.set(
    `thread/${thread_rkey(CHANNEL_ID, subject)}`,
    new TextEncoder().encode(
      JSON.stringify({
        comments: bodies.map((b, i) => ({
          kind: 'comment',
          actor: b.actor,
          subject,
          version: 'bafkreiabc',
          createdAt: `2026-08-22T1${i}:00:00.000Z`,
          sig: `sig-${i}`,
          body: b.body,
          attachments: b.attachments,
        })),
        updatedAt: PUBLISHED_AT,
        withheld,
      }),
    ),
  )
}

/** What the composer handed the Curator: the work of the one pending comment. */
function pendingComment() {
  const keys = [...docStore.keys()].filter((k) => k.startsWith('pending/'))
  expect(keys).toHaveLength(1)
  return JSON.parse(new TextDecoder().decode(docStore.get(keys[0]))).work
}

/** What the Curator does once a pending comment's bytes are up: write its signed record
 *  (`comment_plan`, the Curator's own) and drop the pending record. */
async function writtenByCurator() {
  const work = pendingComment()
  const appKeyHex = useAuthStore.getState().storedKeyHex as string
  const plan = JSON.parse(
    comment_plan(
      appKeyHex,
      JSON.stringify({
        item: ITEM,
        reference: null,
        postAuthor: null,
        body: work.body,
        attachments: [],
        facets: [],
        sealChannel: null,
        minted: [],
      }),
      work.createdAt,
    ),
  ) as { writes: { collection: string; rkey: string; value: string }[] }
  for (const w of plan.writes)
    await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))
  for (const key of [...docStore.keys()].filter((k) =>
    k.startsWith('pending/'),
  )) {
    const [collection, rkey] = [key.slice(0, 7), key.slice(8)]
    await deleteRecord(collection, rkey)
  }
}

describe('integration: a post’s conversation', () => {
  beforeEach(async () => {
    vi.restoreAllMocks()
    resetAllStores()
    usePendingStore.setState({ commands: [] })
    docStore.clear()
    mountAs(
      createFakeApp().createAccount({
        did: 'did:plc:reader',
        handle: 'reader.test',
      }),
    )
    fakeStaged.clear()
    await openDocs(useAuthStore.getState().storedKeyHex as string)
    // The Curator takes no command until this identity's doc is restored.
    await command({ verb: 'mark-restored' })
  })

  it('offers nothing at all on a channel that never turned comments on', async () => {
    // Absent reads as off, so every channel written before the field is a quiet one — the
    // calm shape stays available rather than contradicted.
    manifestSays(undefined)
    published([{ actor: 'did:dht:bob', body: 'should not show' }])
    render(<CommentThread item={ITEM} />)

    await waitFor(() => {
      expect(screen.queryByText('Comments')).toBeNull()
    })
    expect(screen.queryByPlaceholderText('Say something')).toBeNull()
    expect(screen.queryByText('should not show')).toBeNull()
  })

  it('shows what the author published', async () => {
    manifestSays(true)
    published([
      { actor: 'did:dht:bob', body: 'first thing' },
      { actor: 'did:dht:carol', body: 'second thing' },
    ])
    render(<CommentThread item={ITEM} />)

    expect(await screen.findByText('first thing')).toBeTruthy()
    expect(await screen.findByText('second thing')).toBeTruthy()
  })

  it('offers the composer and nothing else when nobody has commented', async () => {
    // Unlabelled, the way the feed's composer is: a box you can type in says what it is,
    // and a heading over it is the app explaining its own furniture.
    manifestSays(true)
    render(<CommentThread item={ITEM} />)
    expect(await screen.findByPlaceholderText('Say something')).toBeTruthy()
    expect(screen.queryByText('Comments')).toBeNull()
    expect(screen.queryByRole('listitem')).toBeNull()
  })

  it('hands what was said to the Curator, and shows it posting', async () => {
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const box = await screen.findByPlaceholderText('Say something')
    await userEvent.type(box, 'worth saying')
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))

    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())
    expect(screen.getByText('worth saying')).toBeTruthy()
    const work = pendingComment()
    expect(work).toMatchObject({
      verb: 'comment',
      on: { channelID: CHANNEL_ID, publishedAt: PUBLISHED_AT },
      version: 'bafkreiabc',
      body: 'worth saying',
    })
    // Nothing the Curator works out for itself rides along.
    expect(Object.keys(work).sort()).toEqual(
      ['body', 'createdAt', 'on', 'verb', 'version'].sort(),
    )
    // And the record is the Curator's to write, after the words are up.
    expect(await listRecords(comment_collection())).toHaveLength(0)
  })

  it('shows your own comment as itself once written, before its host has published it', async () => {
    // Your own acts are instant for you: posting from the press, then the record in your doc,
    // where the host's conversation arrives once it has taken the comment in.
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const box = await screen.findByPlaceholderText('Say something')
    await userEvent.type(box, 'said just now')
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())

    await writtenByCurator()
    usePendingStore.setState({ commands: [] })

    await waitFor(() => expect(screen.queryByText('Posting…')).toBeNull())
    expect(await screen.findByText('said just now')).toBeTruthy()
    expect(screen.getAllByText('said just now')).toHaveLength(1)
    expect([...docStore.keys()].filter((k) => k.startsWith('thread/'))).toEqual(
      [],
    )
  })

  it('shows it once while both its record and its pending command are held', async () => {
    manifestSays(true)
    render(<CommentThread item={ITEM} />)
    await userEvent.type(
      await screen.findByPlaceholderText('Say something'),
      'only once',
    )
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())

    // Written, and the pending record not yet dropped: the record wins.
    const work = pendingComment()
    const appKeyHex = useAuthStore.getState().storedKeyHex as string
    const plan = JSON.parse(
      comment_plan(
        appKeyHex,
        JSON.stringify({
          item: ITEM,
          reference: null,
          postAuthor: null,
          body: work.body,
          attachments: [],
          facets: [],
          sealChannel: null,
          minted: [],
        }),
        work.createdAt,
      ),
    ) as { writes: { collection: string; rkey: string; value: string }[] }
    for (const w of plan.writes)
      await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))

    await waitFor(() => expect(screen.queryByText('Posting…')).toBeNull())
    expect(screen.getAllByText('only once')).toHaveLength(1)
  })

  it('takes your own comment away from its ⋯, even while its host still publishes it', async () => {
    // Your own acts are instant for you. The host's copy is what this device last read of
    // it, and stays until the host folds the withdrawal and this device reads again — on a
    // channel only browsed, not until the page is opened again.
    manifestSays(true)
    useCuratorStore.setState({ docRestore: 'ready' })
    const opened: string[] = []
    render(
      <CommentThread
        item={ITEM}
        onOpenComment={(c) => opened.push(isWithheld(c) ? c.id : 'comment')}
      />,
    )
    await userEvent.type(
      await screen.findByPlaceholderText('Say something'),
      'regretted',
    )
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await writtenByCurator()
    usePendingStore.setState({ commands: [] })

    // The host takes it in and publishes it, the record exactly as written.
    const [rkey] = await listRecords(comment_collection())
    const record = JSON.parse(
      new TextDecoder().decode(docStore.get(`${comment_collection()}/${rkey}`)),
    )
    const subject = engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined)
    await putRecord(
      'thread',
      thread_rkey(CHANNEL_ID, subject),
      new TextEncoder().encode(
        JSON.stringify({
          comments: [record],
          updatedAt: PUBLISHED_AT,
          withheld: [],
        }),
      ),
    )
    await waitFor(() =>
      expect(screen.getAllByText('regretted')).toHaveLength(1),
    )

    vi.spyOn(window, 'confirm').mockReturnValue(true)
    await userEvent.click(screen.getByRole('button', { name: 'More' }))
    await userEvent.click(
      screen.getByRole('menuitem', { name: 'Remove comment' }),
    )

    await waitFor(() => expect(screen.queryByText('regretted')).toBeNull())
    // Removing it from its ⋯ is not opening the comment.
    expect(opened).toEqual([])
    expect(await listRecords(comment_collection())).toHaveLength(0)
  })

  it('keeps your own comment the host publishes while the doc is still being restored', async () => {
    // Before the restore, holding no record of it says nothing about having taken it back.
    manifestSays(true)
    useCuratorStore.setState({ docRestore: 'pending' })
    const myDid = useAuthStore.getState().myDidDht as string
    published([{ actor: myDid, body: 'from before' }])
    render(<CommentThread item={ITEM} />)
    expect(await screen.findByText('from before')).toBeTruthy()
  })

  it('hands a picked file to the Curator with the words', async () => {
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const box = await screen.findByPlaceholderText('Say something')
    await userEvent.type(box, 'look at this')
    const picker = document.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement
    await userEvent.upload(
      picker,
      new File(['png bytes'], 'shot.png', { type: 'image/png' }),
    )
    // Shown as a PREVIEW of what was picked, the same as a post's composer shows it —
    // so the filename is the image's accessible name rather than a label beside it.
    expect(await screen.findByAltText('shot.png')).toBeTruthy()

    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))

    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())
    const work = pendingComment()
    expect(work.files).toHaveLength(1)
    expect(work.files[0]).toMatchObject({
      from: 'staged',
      mimeType: 'image/png',
      filename: 'shot.png',
    })
    expect(
      new TextDecoder().decode(fakeStaged.get(work.files[0].stagedID)),
    ).toBe('png bytes')
    // And the picker is empty again, so the next comment does not re-send it.
    expect(screen.queryByAltText('shot.png')).toBeNull()
  })

  it('lets a picked file be taken back before anything is handed over', async () => {
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const picker = document.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement
    await userEvent.upload(
      picker,
      new File(['x'], 'mistake.png', { type: 'image/png' }),
    )
    expect(await screen.findByAltText('mistake.png')).toBeTruthy()

    await userEvent.click(
      screen.getByRole('button', { name: 'Remove mistake.png' }),
    )
    await waitFor(() => {
      expect(screen.queryByAltText('mistake.png')).toBeNull()
    })

    await userEvent.type(
      await screen.findByPlaceholderText('Say something'),
      'just words',
    )
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())
    expect(pendingComment().files).toBeUndefined()
    expect(fakeStaged.size).toBe(0)
  })

  it('takes a comment of files and no words', async () => {
    // A post with only an image is ordinary, and a remark with only an image is the same
    // act — so the form allows it and the command takes it.
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const picker = document.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement
    await userEvent.upload(
      picker,
      new File(['png bytes'], 'wordless.png', { type: 'image/png' }),
    )
    expect(await screen.findByAltText('wordless.png')).toBeTruthy()

    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())
    const work = pendingComment()
    expect(work.body).toBe('')
    expect(work.files).toHaveLength(1)
  })

  it('names a library item as held rather than handing its bytes over', async () => {
    // Attaching something already in this scope must never make it the comment's to give
    // back: the library still points at those bytes. Named as held, the Curator neither
    // uploads it nor marks it for reclaim (`pin_curator::pending`).
    manifestSays(true)
    useComposeStore.setState({
      armedItem: {
        item: {
          id: 'lib-1',
          itemURL: 'sia://already-mine',
          mimeType: 'image/png',
          byteSize: 9,
          contentHash: 'bafkreialreadymine',
          filename: 'kept.png',
        },
        channel: { authorHandle: '', channelID: 'library', name: 'Library' },
        objectID: 'obj-in-my-library',
      },
    } as never)
    render(<CommentThread item={ITEM} />)

    // Clicking the box with something armed is what attaches it — the same gesture the
    // feed's composer has.
    await userEvent.click(await screen.findByPlaceholderText('Say something'))
    await userEvent.type(
      await screen.findByPlaceholderText('Say something'),
      'this one',
    )
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }))
    await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())

    const work = pendingComment()
    expect(work.files).toHaveLength(1)
    expect(work.files[0]).toMatchObject({
      from: 'held',
      url: 'sia://already-mine',
      contentHash: 'bafkreialreadymine',
    })
    expect(fakeStaged.size).toBe(0)
  })

  it('takes only as many files as a record can hold, and says so', async () => {
    // Said rather than silently dropped: a picker that quietly took four of five would
    // publish a comment missing a file the person believed they had attached.
    manifestSays(true)
    const { max_comment_attachments } = await import(
      '../../crates/pin-core/pkg/pin_core.js'
    )
    const cap = max_comment_attachments()
    render(<CommentThread item={ITEM} />)

    const picker = document.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement
    await userEvent.upload(
      picker,
      Array.from(
        { length: cap + 1 },
        (_, i) => new File(['x'], `f${i}.png`, { type: 'image/png' }),
      ),
    )

    expect(
      await screen.findByText(`A comment can carry at most ${cap} files`),
    ).toBeTruthy()
    expect(screen.queryByAltText(`f${cap}.png`)).toBeNull()
    expect(screen.getByAltText(`f${cap - 1}.png`)).toBeTruthy()
  })

  it('shows the files a published comment carries', async () => {
    manifestSays(true)
    published([
      {
        actor: 'did:dht:bob',
        body: 'with a picture',
        attachments: [
          {
            url: 'sia://missing#encryption_key=k',
            mimeType: 'image/png',
            filename: 'theirs.png',
            byteSize: 12,
            contentHash: 'bafkreitheirs',
          },
        ],
      },
    ])
    render(<CommentThread item={ITEM} />)

    expect(await screen.findByText('with a picture')).toBeTruthy()
    // These bytes are the COMMENTER's, so a URL nobody here can resolve is ordinary rather
    // than an error state — and it says so rather than leaving a blank tile.
    expect(await screen.findByText('theirs.png — unavailable')).toBeTruthy()
  })

  it('renders a comment as a post row, under its author’s own identity', async () => {
    // A comment is written by a PERSON, who has no channel — so the row's heading is their
    // identity rather than a channel's, and it goes through the same component a post's
    // does. Two lookalike rows would drift; one cannot.
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])
    render(<CommentThread item={ITEM} onHandleClick={() => {}} />)

    expect(await screen.findByText('worth saying')).toBeTruthy()
    // The heading is the commenter and it is reachable, exactly as a post's author is.
    const heading = screen.getByRole('button', { name: /View did:dht:/ })
    expect(heading).toBeTruthy()
    // And an avatar sits beside it — the hash-derived mark, since this DID publishes no
    // profile in the fake world.
    expect(heading.querySelector('div[aria-hidden="true"]')).toBeTruthy()
  })

  it('sends you to whoever wrote a comment', async () => {
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])
    const opened: string[] = []
    render(<CommentThread item={ITEM} onHandleClick={(h) => opened.push(h)} />)

    await screen.findByText('worth saying')
    await userEvent.click(screen.getByRole('button', { name: /View did:dht:/ }))
    // The DID, never the display name: a name is self-asserted and non-unique, and the
    // identity is the key.
    expect(opened).toEqual(['did:dht:bob'])
  })

  it('colours a commenter’s mark by their DID, not by what they call themselves', async () => {
    // A name is self-asserted and mutable; the DID is the identity. Keying the mark on the
    // name would make somebody renaming themselves change colour, which reads as a
    // different person.
    const { IdentityAvatar } = await import('../components/IdentityAvatar')
    const { container: first } = render(
      <IdentityAvatar didDht="did:dht:bob" name="Bob" />,
    )
    const { container: renamed } = render(
      <IdentityAvatar didDht="did:dht:bob" name="Roberta" />,
    )
    const colourOf = (c: HTMLElement) =>
      (c.querySelector('div[aria-hidden="true"]') as HTMLElement).style
        .backgroundColor
    expect(colourOf(first)).toBe(colourOf(renamed))
    expect(colourOf(first)).not.toBe('')

    // A different person is a different colour.
    const { container: other } = render(
      <IdentityAvatar didDht="did:dht:carol" name="Bob" />,
    )
    expect(colourOf(other)).not.toBe(colourOf(first))
  })

  it('opens one comment’s own page from the thread', async () => {
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])
    const opened: string[] = []
    render(
      <CommentThread
        item={ITEM}
        onOpenComment={(c) =>
          opened.push(isWithheld(c) ? c.id : (c.body ?? ''))
        }
      />,
    )

    await userEvent.click(await screen.findByText('worth saying'))
    expect(opened).toEqual(['worth saying'])
  })

  it('a comment’s thread is its replies, addressed at the comment', async () => {
    // One level at a time, the way every microblog does it: this shows what was said back
    // to THIS comment, and each of those carries its own count and its own page. The count
    // and the list agree at every level because the fold counts against the subject a
    // record names.
    manifestSays(true)
    const parent = {
      actor: 'did:dht:bob',
      createdAt: '2026-08-25T09:00:00.000Z',
    }
    const replySubject = comment_subject(parent.actor, parent.createdAt)
    docStore.set(
      `thread/${thread_rkey(CHANNEL_ID, replySubject)}`,
      new TextEncoder().encode(
        JSON.stringify({
          comments: [
            {
              kind: 'comment',
              actor: 'did:dht:carol',
              subject: replySubject,
              version: 'sig-of-parent',
              createdAt: '2026-08-25T10:00:00.000Z',
              sig: 'sig-carol',
              body: 'answering that',
            },
          ],
          updatedAt: PUBLISHED_AT,
          withheld: [],
        }),
      ),
    )

    render(
      <CommentThread
        item={{ ...ITEM, contentHash: 'sig-of-parent', comment: parent }}
      />,
    )

    // The reply is what shows, read from the parent COMMENT's address rather than the
    // post's.
    expect(await screen.findByText('answering that')).toBeTruthy()
  })

  it('renders a mention in a comment as a link to whoever it names', async () => {
    // A comment carries facets exactly as a post does, and goes through the same renderer —
    // so what a reader clicks resolves to the DID the commenter picked rather than to an
    // @name that matches nobody.
    manifestSays(true)
    const subject = engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined)
    docStore.set(
      `thread/${thread_rkey(CHANNEL_ID, subject)}`,
      new TextEncoder().encode(
        JSON.stringify({
          comments: [
            {
              kind: 'comment',
              actor: 'did:dht:bob',
              subject,
              version: 'bafkreiabc',
              createdAt: '2026-08-26T10:00:00.000Z',
              sig: 'sig-bob',
              body: 'ask @alice',
              facets: [
                {
                  index: { byteStart: 4, byteEnd: 10 },
                  features: [
                    {
                      $type: 'pin.mention',
                      did: 'did:dht:alice',
                      handle: 'alice',
                    },
                  ],
                },
              ],
            },
          ],
          updatedAt: PUBLISHED_AT,
          withheld: [],
        }),
      ),
    )

    const opened: string[] = []
    render(<CommentThread item={ITEM} onHandleClick={(h) => opened.push(h)} />)

    const link = await screen.findByText('@alice')
    // By the DID, never the name: a name is self-asserted, and no directory is found by one.
    expect(link.getAttribute('data-mention-handle')).toBe('did:dht:alice')
    await userEvent.click(link)
    expect(opened).toEqual(['did:dht:alice'])
  })

  it('gives a comment the same gestures a post has', async () => {
    // The point of one row with two adapters: a comment is likeable, keepable and
    // circulable exactly as a post is, and its comment count is its replies. The
    // hand-rolled row this replaced offered only two of the four.
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])
    render(<CommentThread item={ITEM} />)

    expect(await screen.findByText('worth saying')).toBeTruthy()
    // A like, which a comment could not carry before.
    expect(screen.getByTitle('Like')).toBeTruthy()
    // And a repost, offered because this channel is public.
    expect(screen.getByLabelText('Repost')).toBeTruthy()
  })

  it('counts the comment’s own engagement, never the post’s', async () => {
    // The adapter derives a comment's subject from who wrote it and when. Get that wrong
    // and the row silently shows the POST's numbers — a plausible-looking row that is
    // wrong about whose engagement it is reporting.
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])

    const cache = (subject: string, likes: number) =>
      docStore.set(
        `tally/${tally_rkey(CHANNEL_ID, subject)}`,
        new TextEncoder().encode(
          JSON.stringify({
            kinds: { like: { count: likes, setRoot: 'r', sampleActors: [] } },
            updatedAt: PUBLISHED_AT,
          }),
        ),
      )
    cache(engagement_subject(CHANNEL_ID, PUBLISHED_AT, undefined), 9)
    cache(comment_subject('did:dht:bob', '2026-08-22T10:00:00.000Z'), 2)

    render(<CommentThread item={ITEM} />)

    // The comment's own figure, not the post's.
    await waitFor(() => expect(screen.getByText('2')).toBeInTheDocument())
    expect(screen.queryByText('9')).toBeNull()
  })

  it('offers no pin on a comment whose author has minted no body object', async () => {
    // Null pin rather than a dead button: there is nothing to take custody OF until there
    // is an address, and a comment whose author never ran a Curator has none.
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'no object yet' }])
    render(<CommentThread item={ITEM} />)

    expect(await screen.findByText('no object yet')).toBeTruthy()
    expect(screen.queryByTitle(/Pin to your storage/)).toBeNull()
  })

  it('does not write an empty comment', async () => {
    // Nothing to say is not a thing to say. A record with no body is one the receiver
    // refuses outright, so the form must never produce one.
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const box = await screen.findByPlaceholderText('Say something')
    await userEvent.type(box, '   ')
    expect(
      (screen.getByRole('button', { name: 'Reply' }) as HTMLButtonElement)
        .disabled,
    ).toBe(true)
    expect(await listRecords(comment_collection())).toHaveLength(0)

    // And submitted around the button, which a form can be. Nothing is written either way,
    // and the enforcement is in pin-engagement rather than here: an empty body fails
    // verification, so it cannot be signed at all. The form's own check is redundant
    // defence, and this asserts the outcome rather than crediting the wrong guard.
    fireEvent.submit(box.closest('form') as HTMLFormElement)
    await waitFor(async () => {
      expect(await listRecords(comment_collection())).toHaveLength(0)
    })
    expect([...docStore.keys()].some((k) => k.startsWith('pending/'))).toBe(
      false,
    )
  })

  it('counts in bytes, and only once the count is worth showing', async () => {
    // The receiver's limit is in bytes, so a form counting characters would let through
    // four times what a host accepts and move the refusal to the signature.
    //
    // And it stays quiet until you are near it: a running total on an empty box is chrome,
    // where the same number as you approach a limit you can actually hit is information.
    manifestSays(true)
    render(<CommentThread item={ITEM} />)

    const box = await screen.findByPlaceholderText('Say something')
    await userEvent.type(box, '😀')
    expect(screen.queryByText(/bytes/)).toBeNull()

    const max = await maxCommentBytes()
    // One emoji is four bytes, so this lands just inside the limit and well past the
    // threshold — the remaining count is what shows, not the running one.
    fireEvent.change(box, { target: { value: `${'x'.repeat(max - 4)}😀` } })
    await waitFor(() => {
      expect(screen.getByText('0 bytes left')).toBeTruthy()
    })
  })

  it("stands a placeholder in for a muted or blocked person's comment", async () => {
    // A mute can be shown from here; a block cannot. Either way the replies under it stay
    // reachable, since what other people said back is theirs.
    manifestSays(true)
    useModerationStore.setState({
      moderation: {
        blocked: { 'did:dht:carol': null },
        mutedPeople: ['did:dht:bob'],
        mutedChannels: [],
      },
    })
    published([
      { actor: 'did:dht:bob', body: 'bob muted' },
      { actor: 'did:dht:carol', body: 'carol blocked' },
      { actor: 'did:dht:dave', body: 'dave plain' },
    ])
    const opened: string[] = []
    render(
      <CommentThread
        item={ITEM}
        onOpenComment={(c) => opened.push(isWithheld(c) ? c.id : c.actor)}
      />,
    )

    await waitFor(() => {
      expect(screen.getByText('dave plain')).toBeInTheDocument()
    })
    expect(screen.queryByText('bob muted')).toBeNull()
    expect(screen.queryByText('carol blocked')).toBeNull()
    expect(screen.getByText('From someone you muted')).toBeInTheDocument()
    expect(screen.getByText('From someone you blocked')).toBeInTheDocument()

    // Newest first, as the Curator publishes: carol's, then bob's.
    const replies = screen.getAllByRole('button', { name: 'Replies' })
    expect(replies).toHaveLength(2)
    await userEvent.click(replies[0])
    expect(opened, 'the blocked comment still leads to its replies').toEqual([
      'did:dht:carol',
    ])

    const show = screen.getAllByRole('button', { name: 'Show' })
    expect(show, 'only the mute offers it').toHaveLength(1)
    await userEvent.click(show[0])
    expect(screen.getByText('bob muted')).toBeInTheDocument()
    expect(screen.queryByText('carol blocked')).toBeNull()
  })

  it('puts a placeholder where the host withheld a comment, and leads to its replies', async () => {
    // Only its address and its time are published, so that is all it shows: no author, no
    // words, and nothing to reveal it with. Its place in time is kept among the rest.
    manifestSays(true)
    published(
      [
        { actor: 'did:dht:bob', body: 'the earlier one' },
        { actor: 'did:dht:dave', body: 'the later one' },
      ],
      [{ id: 'withheldcommentid', createdAt: '2026-08-22T10:30:00.000Z' }],
    )
    const opened: string[] = []
    render(
      <CommentThread
        item={ITEM}
        onOpenComment={(c) => opened.push(isWithheld(c) ? c.id : c.actor)}
      />,
    )

    await waitFor(() => {
      expect(screen.getByText('Comment withheld')).toBeInTheDocument()
    })
    const order = [
      screen.getByText('the later one'),
      screen.getByText('Comment withheld'),
      screen.getByText('the earlier one'),
    ]
    for (let i = 1; i < order.length; i++) {
      expect(
        order[i - 1].compareDocumentPosition(order[i]) &
          Node.DOCUMENT_POSITION_FOLLOWING,
        'newest first, the placeholder in its own place',
      ).toBeTruthy()
    }
    expect(screen.queryByRole('button', { name: 'Show' })).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: 'Replies' }))
    expect(opened).toEqual(['withheldcommentid'])
  })

  it('offers no composer on a thread whose head is by somebody blocked', async () => {
    // A reply is delivered to whoever the thread answers, and a block is the end of that.
    manifestSays(true)
    published([{ actor: 'did:dht:bob', body: 'worth saying' }])
    const { rerender } = render(<CommentThread item={ITEM} />)
    await waitFor(() =>
      expect(screen.getByPlaceholderText('Say something')).toBeInTheDocument(),
    )

    useModerationStore.setState({
      moderation: {
        blocked: { 'did:dht:author': null },
        mutedPeople: [],
        mutedChannels: [],
      },
    })
    rerender(<CommentThread item={ITEM} />)
    await waitFor(() =>
      expect(screen.queryByPlaceholderText('Say something')).toBeNull(),
    )
    expect(
      screen.getByText('worth saying'),
      'what others said is still there to read',
    ).toBeInTheDocument()
  })

  describe('on a channel this identity only looked at', () => {
    it('offers the composer once the visit records that it takes comments', async () => {
      render(<CommentThread item={ITEM} />)
      expect(screen.queryByPlaceholderText('Say something')).toBeNull()

      // The visit lands while the page is open, as it does when a post page opens.
      const { putRecord } = await import('../lib/docs')
      sighted(true)
      await putRecord(
        sighting_collection(),
        sighting_channel_rkey(CHANNEL_ID),
        docStore.get(
          `${sighting_collection()}/${sighting_channel_rkey(CHANNEL_ID)}`,
        ) as Uint8Array,
      )
      expect(
        await screen.findByPlaceholderText('Say something'),
      ).toBeInTheDocument()
    })

    it('offers nothing where the channel takes no comments, or only its profile was read', async () => {
      sighted(undefined, 'private')
      render(<CommentThread item={ITEM} />)
      await new Promise((r) => setTimeout(r, 100))
      expect(screen.queryByPlaceholderText('Say something')).toBeNull()
    })

    it('hands a comment on it to the Curator, which names the post from the visit', async () => {
      // Whose post it is and whether it is public are the Curator's to read from the
      // sighting (`pin_curator::pending`); the command carries neither.
      sighted(true)
      render(<CommentThread item={ITEM} />)

      const box = await screen.findByPlaceholderText('Say something')
      await userEvent.type(box, 'from a stranger')
      await userEvent.click(screen.getByRole('button', { name: 'Reply' }))

      await waitFor(() => expect(screen.getByText('Posting…')).toBeTruthy())
      expect(pendingComment()).toMatchObject({
        verb: 'comment',
        on: { channelID: CHANNEL_ID, publishedAt: PUBLISHED_AT },
        body: 'from a stranger',
      })
    })

    it('names the author in a gesture’s reference only when the channel is public', async () => {
      const { referenceAuthorFor } = await import('../lib/engagement')
      expect(await referenceAuthorFor(CHANNEL_ID)).toBeNull()
      sighted(true)
      expect(await referenceAuthorFor(CHANNEL_ID)).toBe('did:dht:author')
      sighted(true, 'private')
      expect(await referenceAuthorFor(CHANNEL_ID)).toBeNull()
    })

    it('lets a public channel’s comments mention anybody', async () => {
      const { renderHook } = await import('@testing-library/react')
      const { useMentionAudience } = await import(
        '../lib/hooks/useMentionAudience'
      )
      const unknown = renderHook(() =>
        useMentionAudience({
          channelID: CHANNEL_ID,
          publishedAt: PUBLISHED_AT,
        }),
      )
      await waitFor(() => expect(unknown.result.current).not.toBeNull())
      unknown.unmount()

      sighted(true)
      const open = renderHook(() =>
        useMentionAudience({
          channelID: CHANNEL_ID,
          publishedAt: PUBLISHED_AT,
        }),
      )
      await waitFor(() => expect(open.result.current).toBeNull())
    })
  })
})
