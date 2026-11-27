import { useEffect, useState } from 'react'
import { personVerdict } from '../../core/moderation'
import { call } from '../../lib/api'
import {
  isWithheld,
  type PublishedComment,
  type ThreadEntry,
} from '../../lib/channelConversations'
import { commentOn, withdrawComment } from '../../lib/comments'
import type { EndorsedItem } from '../../lib/engagement'
import { useConversation } from '../../lib/hooks/useConversation'
import {
  useIdentityName,
  useIdentityProfile,
} from '../../lib/hooks/useIdentityName'
import { useModeration } from '../../lib/hooks/useModeration'
import { usePostingComments } from '../../lib/hooks/usePending'
import { useKnownChannel } from '../../lib/sightings'
import { stageFiles } from '../../lib/stageFiles'
import { useAuthStore } from '../../stores/auth'
import { usePendingStore } from '../../stores/pending'
import { Composer, type ComposerSubmission } from '../Composer'
import { IdentityAvatar } from '../IdentityAvatar'
import { PostRow } from '../PostRow'
import { RichBody } from '../RichBody'
import { Withheld } from '../Withheld'
import { CommentBody } from './CommentBody'

// A post's conversation, and somewhere to add to it.
//
// Only on a post whose channel takes comments — absent on the manifest reads as off, so
// every channel written before the field is a quiet one and stays that way until its owner
// says otherwise.
//
// WHAT IS SHOWN IS WHAT THE AUTHOR PUBLISHES, plus what this identity said that the author
// has not published yet. A comment written here is a Curator command: it shows greyed as
// "Posting…" from the press while its words and files go up, then as itself once the
// Curator has written its record — your own acts are instant for you — and reaches the
// author by the Curator's own routes. Whether they took it in is a question about THEIR
// surface, answered by it staying once they publish their conversation.
//
// KEEPING one is offered when its author has minted its body object, and not before: there
// is nothing to take custody of until there is an address, and a comment whose author has
// never run a Curator has none. A kept comment is a library pin — bytes in your scope that
// were never published to a channel of yours — whose origin names the post it sits under.
//
// FILES belong to the commenter, not to the host. The host publishes the words and holds a
// pointer at everything else, so a comment's media reads out of whoever wrote it's own Sia
// scope and lasts exactly as long as they go on paying for it. Which is why a broken file
// here is ordinary rather than alarming: a repack on their side rewrites the URL until the
// host next crawls them, and the conversation survives its pictures.

/** How much a composer will take, in bytes. Read once — it comes from the receiver's own
 *  limit, so a form that allowed more would produce records nobody would keep. */
const LIMIT_UNKNOWN = 0

/** How many files a comment may carry, before the answer has come back from Rust. Zero
 *  reads as "not yet known", and the picker stays shut until it is — offering a file the
 *  record could not hold would fail at the signature, having uploaded it first. */
const FILE_CAP_UNKNOWN = 0

function CommentRow({
  comment,
  post,
  onWithdraw,
  onOpenPerson,
  onOpen,
}: {
  comment: PublishedComment
  post: { channelID: string; publishedAt: string }
  onWithdraw?: () => void
  onOpenPerson?: (id: string) => void
  /** Opening this comment's own page, where its replies are. */
  onOpen?: () => void
}) {
  const moderation = useModeration()
  const verdict = moderation ? personVerdict(comment.actor, moderation) : null
  const [shown, setShown] = useState(false)

  // Withheld in its place, and the way to its replies kept: what other people said back to
  // it is theirs, and nobody here muted them.
  if (verdict === 'blocked' || (verdict === 'muted' && !shown)) {
    return (
      <li>
        <Withheld
          verdict={verdict}
          onShow={() => setShown(true)}
          onOpen={onOpen}
          openLabel="Replies"
        />
      </li>
    )
  }

  return (
    <li>
      <PostRow
        identity={{ kind: 'person', didDht: comment.actor }}
        at={comment.createdAt}
        onOpen={onOpen}
        onOpenPerson={onOpenPerson}
      >
        <CommentBody
          comment={comment}
          post={post}
          onHandleClick={onOpenPerson}
        />
        {/* Taking your own back. Below the gestures rather than in the header, because it
            is not one of them: the others are things anybody does to a comment, and this is
            the only thing only its author can do. */}
        {onWithdraw && (
          <button
            type="button"
            onClick={(e) => {
              // The row opens the comment's page; taking it back is not opening it.
              e.stopPropagation()
              onWithdraw()
            }}
            className="text-xs text-neutral-500 hover:text-neutral-900 cursor-pointer"
          >
            remove
          </button>
        )}
      </PostRow>
    </li>
  )
}

export function CommentThread({
  item,
  onHandleClick,
  onOpenComment,
}: {
  item: EndorsedItem
  /** Opening whoever wrote a comment. A commenter is a person rather than a channel, so
   *  this is the same handler a post row uses for its author. */
  onHandleClick?: (handle: string) => void
  /** Opening one comment's own page, where its replies are. Absent where there is nowhere
   *  to go — a comment row still renders, it just does not open. */
  onOpenComment?: (comment: ThreadEntry) => void
}) {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const myProfile = useIdentityProfile(myDidDht ?? '')
  const myName = useIdentityName(myDidDht ?? '')
  // From the manifest when this identity reads the channel, else from what it recorded
  // when it looked at it — so a post on a channel you only opened takes comments too.
  const channel = useKnownChannel(item.channelID)
  const takesComments = channel?.comments === true
  // Who a reply here answers: the comment at the head of this thread, or the post's author.
  const postAuthor = channel?.author
  const answers = item.comment?.actor ?? postAuthor
  const blocked = useModeration()?.blocked
  const conversation = useConversation(item)

  const on = commentOn(item)
  const posting = usePostingComments(on)
  // How far handing over the picked files has got, while it is under way.
  const [preparing, setPreparing] = useState<string | null>(null)

  const [limit, setLimit] = useState(LIMIT_UNKNOWN)
  const [fileCap, setFileCap] = useState(FILE_CAP_UNKNOWN)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void (async () => {
      const { maxCommentBytes, maxCommentAttachments } = await import(
        '../../lib/comments'
      )
      const [max, files] = await Promise.all([
        maxCommentBytes(),
        maxCommentAttachments(),
      ])
      if (!cancelled) {
        setLimit(max)
        setFileCap(files)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  if (!takesComments) return null

  // The ONE thing that differs from writing a post, which is why everything else is shared:
  // a post hands its bytes to the channel it is published on, and a comment goes on
  // carrying its own — the record points at objects in the commenter's own scope.
  async function submit(submission: ComposerSubmission) {
    if (!storedKeyHex) throw new Error('Not signed in')
    setError(null)
    try {
      const files = await stageFiles(submission, setPreparing)
      const id = crypto.randomUUID()
      const command = {
        verb: 'comment',
        on,
        version: item.contentHash ?? '',
        body: submission.body,
        ...(submission.facets.length > 0 ? { facets: submission.facets } : {}),
        ...(files.length > 0 ? { files } : {}),
      } as const
      const answer = await call(command, id)
      if (answer.error) throw new Error(answer.error.message)
      // In the thread on the press, ahead of the read that will say the same.
      const { createdAt } = answer.ok as { createdAt: string }
      const pending = usePendingStore.getState()
      if (!pending.commands.some((c) => c.id === id)) {
        pending.apply([
          ...pending.commands,
          {
            ...command,
            facets: command.facets,
            files: command.files,
            createdAt,
            uploaded: false,
            id,
            at: createdAt,
          },
        ])
      }
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e)
      setError(message)
      // Thrown so the composer keeps the draft: nothing was said.
      throw e
    } finally {
      setPreparing(null)
    }
  }

  async function remove(comment: PublishedComment) {
    if (!storedKeyHex) return
    try {
      await withdrawComment(
        storedKeyHex,
        item,
        // Derived from the record, the same way its address was.
        await commentIDOf(comment),
      )
    } catch {
      // The record is either gone or it isn't; the thread re-reads either way when the
      // author next publishes, so there is nothing to report that a retry wouldn't fix.
    }
  }

  // The comments and the placeholders for what the host withheld, in one list newest
  // first: both are published newest first, so this is the order the host put them in.
  const rows: ThreadEntry[] = [
    ...(conversation?.comments ?? []),
    ...(conversation?.withheld ?? []),
  ].sort((a, b) => b.createdAt.localeCompare(a.createdAt))
  // What this identity is still saying, newest first, until its record is in the rows.
  const said = new Set(
    rows.flatMap((r) =>
      !isWithheld(r) && r.actor === myDidDht ? [r.createdAt] : [],
    ),
  )
  const stillPosting = posting
    .filter((p) => !said.has(p.createdAt))
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
  // Read and not added to when what heads it is withheld — only its address is published,
  // and a reply is delivered to the comment's author as well as the host — or is by
  // somebody this identity blocked, since a block is the end of answering them.
  const readOnly =
    item.withheld !== undefined ||
    (answers !== undefined && blocked !== undefined && answers in blocked)

  return (
    // Its own card on the app's canvas, the way every other block of content is. It brings
    // the card with it rather than being wrapped by its callers, because it renders NOTHING
    // on a channel that takes no comments — and a caller wrapping it would leave an empty
    // card sitting under those posts.
    <section className="space-y-4">
      {/* The composer FIRST and unlabelled, the way the feed's is. A box you can type in
          says what it is; a heading over it is the app explaining its own furniture. It
          sits above the replies for the same reason every microblog puts it there — the
          thing you came to do is nearer than the thing you came to read. */}
      {!readOnly && (
        <Composer
          avatar={
            /* Yourself, not a channel: a comment is written as you. The feed's composer
             shows the voice you are publishing AS, and a comment has none to pick. */
            <IdentityAvatar
              didDht={myDidDht ?? ''}
              name={myName}
              avatarURL={myProfile?.avatarURL ?? undefined}
            />
          }
          placeholder="Say something"
          submitLabel="Reply"
          error={error}
          /* BYTES, not characters: a host counts bytes and would refuse a longer record, so
           counting anything else here would let someone write what cannot be published. */
          limit={{ unit: 'bytes', max: limit === LIMIT_UNKNOWN ? null : limit }}
          attachmentCap={fileCap === FILE_CAP_UNKNOWN ? 0 : fileCap}
          attachmentCapMessage={`A comment can carry at most ${fileCap} files`}
          bodyTextClass="text-sm"
          busy={preparing !== null}
          busyLabel={preparing ?? undefined}
          onSubmit={submit}
          mentionTarget={{
            channelID: item.channelID,
            publishedAt: item.publishedAt,
          }}
        />
      )}

      {rows.length + stillPosting.length > 0 && (
        <ul className="bg-white border border-neutral-200 rounded-lg p-5 space-y-3">
          {stillPosting.map((p) => (
            <li key={p.id} className="opacity-60" aria-busy="true">
              <PostRow
                identity={{ kind: 'person', didDht: myDidDht ?? '' }}
                at={p.createdAt}
              >
                <RichBody body={p.body} textClass="text-sm" />
                <p className="text-xs text-neutral-500">Posting…</p>
              </PostRow>
            </li>
          ))}
          {rows.map((c) =>
            isWithheld(c) ? (
              <li key={c.id}>
                <Withheld
                  verdict="withheld"
                  onOpen={onOpenComment && (() => onOpenComment(c))}
                  openLabel="Replies"
                />
              </li>
            ) : (
              <CommentRow
                key={c.sig}
                comment={c}
                post={{
                  channelID: item.channelID,
                  publishedAt: item.publishedAt,
                }}
                onWithdraw={
                  c.actor === myDidDht ? () => void remove(c) : undefined
                }
                onOpenPerson={onHandleClick}
                onOpen={onOpenComment && (() => onOpenComment(c))}
              />
            ),
          )}
        </ul>
      )}
    </section>
  )
}

/** A published comment's own id, derived from the record exactly as the address was.
 *
 *  From Rust, so what this identity deletes is what it wrote: deriving the id a second way
 *  here would be a second implementation of the record's identity. */
async function commentIDOf(comment: PublishedComment): Promise<string> {
  const { comment_subject } = await import(
    '../../../crates/pin-core/pkg/pin_core.js'
  )
  return comment_subject(comment.actor, comment.createdAt)
}
