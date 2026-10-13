import { useEffect, useMemo, useRef, useState } from 'react'
import {
  comment_collection,
  comment_subject,
  engagement_subject,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { FeedEntry } from '../core/feed'
import { ensureWasm } from '../core/wasm'
import { type ActivityItem, markActivityShown } from '../lib/activity'
import {
  type CommentRecord,
  commentEntry,
  type PostCoords,
  postAt,
  postOf,
} from '../lib/activityTarget'
import { useActivity } from '../lib/hooks/useActivity'
import { heldChannels } from '../lib/hooks/usePortalResolution'
import { readAll } from '../lib/records'
import { makePortalResolver } from '../lib/repost'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { PersonRow } from './PersonRow'

// The Activity page (rendered inside a FormCard by Home): everything addressed to you or
// done to something you wrote, newest first, worked out by the Curator.
//
// Opening it marks what it shows as seen, so the sidebar's count clears at once — and the
// rows that were unread when you arrived stay marked as new for as long as you are here,
// so you can still see what was. Something that arrives while the page is open is not
// marked: it was never what you opened the page to see.

const PAGE = 30

/** A comment of yours, as far as a row needs it: what it was said under, its words, and the
 *  record, which is what opening it shows. */
type OwnComment = { postSubject: string; body?: string; record: CommentRecord }

/** Who did what, in a row's second line. */
function describe(
  item: ActivityItem,
  post: FeedEntry | undefined,
  comment: OwnComment | undefined,
  channelNames: Map<string, string>,
): string {
  const quote = (text: string | undefined) => (text ? ` · “${text}”` : '')
  const postText = post ? post.item.summary || post.item.title : undefined
  if (item.kind === 'follow') {
    const channel = channelNames.get(item.subject)
    return channel ? `followed ${channel}` : 'followed you'
  }
  if (item.kind === 'mention' && item.post)
    return `mentioned you in a post${quote(postText)}`
  if (item.kind === 'mention') return `mentioned you${quote(item.record?.body)}`
  if (item.kind === 'comment') {
    const words = item.record?.body
    return comment
      ? `replied to your comment${quote(words)}`
      : `commented${quote(words)}`
  }
  const verb =
    item.kind === 'like'
      ? 'liked'
      : item.kind === 'pin'
        ? 'pinned'
        : item.kind === 'repost'
          ? 'reposted'
          : item.kind
  return comment
    ? `${verb} your comment${quote(comment.body)}`
    : `${verb} your post${quote(postText)}`
}

function itemKey(item: ActivityItem): string {
  return `${item.kind}:${item.subject}:${item.actor}:${item.record?.createdAt ?? ''}`
}

export function ActivityView({
  onOpenEntry,
  onHandleClick,
}: {
  onOpenEntry: (entry: FeedEntry) => void
  onHandleClick: (handle: string) => void
}) {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const client = useAuthStore((s) => s.client)
  const myChannels = useAuthStore((s) => s.myChannels)
  const entries = useFeedStore((s) => s.entries)
  const [limit, setLimit] = useState(PAGE)
  const page = useActivity(limit)

  // Which of your posts each subject names, and which of your comments. A subject is a
  // hash, so the only way to read one is to recompute it over what you hold.
  const [posts, setPosts] = useState<Map<string, FeedEntry>>(new Map())
  const [comments, setComments] = useState<Map<string, OwnComment>>(new Map())
  const owned = useMemo(
    () => new Set(myChannels.map((c) => c.channelID)),
    [myChannels],
  )
  const channelNames = useMemo(
    () => new Map(myChannels.map((c) => [c.channelID, c.name])),
    [myChannels],
  )
  useEffect(() => {
    let cancelled = false
    void (async () => {
      await ensureWasm()
      const next = new Map<string, FeedEntry>()
      for (const entry of entries) {
        if (entry.repost || entry.comment) continue
        if (!owned.has(entry.channel.channelID)) continue
        const { channelID } = entry.channel
        const { publishedAt } = entry.item
        next.set(engagement_subject(channelID, publishedAt, undefined), entry)
        for (const att of entry.item.attachments ?? []) {
          if (att.contentHash)
            next.set(
              engagement_subject(channelID, publishedAt, att.contentHash),
              entry,
            )
        }
      }
      const mine = new Map<string, OwnComment>()
      type Held = CommentRecord & { subject: string }
      for (const [, c] of await readAll<Held>(comment_collection()).catch(
        () => [] as [string, Held][],
      )) {
        mine.set(comment_subject(c.actor, c.createdAt), {
          postSubject: c.subject,
          body: c.body,
          record: c,
        })
      }
      if (!cancelled) {
        setPosts(next)
        setComments(mine)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [entries, owned])

  // Marked on arriving, and again for what each "Show more" adds. Never for what arrives
  // while the page is open.
  const [newOnArrival, setNewOnArrival] = useState<Set<string>>(new Set())
  const marked = useRef(0)
  useEffect(() => {
    if (!page || !storedKeyHex) return
    if (page.items.length <= marked.current) return
    const shown = page.items.slice(marked.current)
    marked.current = page.items.length
    setNewOnArrival((prev) => {
      const next = new Set(prev)
      for (const item of shown) if (item.unread) next.add(itemKey(item))
      return next
    })
    void markActivityShown(storedKeyHex, shown).catch(() => {
      // An unmarked page stays unread, which is the side to fail on.
    })
  }, [page, storedKeyHex])

  // A comment opens on its own page under its post, wherever the post is: out of the feed
  // when it is there, otherwise resolved the way a repost resolves its source.
  const openComment = (
    record: CommentRecord,
    at: PostCoords | null,
    onOwnPost: FeedEntry | undefined,
  ) => {
    void (async () => {
      const post =
        onOwnPost ??
        (at && client
          ? await postAt(at, entries, (t) =>
              makePortalResolver(client, heldChannels()).resolve(t),
            )
          : null)
      if (post) onOpenEntry(commentEntry(post, record))
    })().catch((e) => console.warn('could not open the comment:', e))
  }

  // A post that mentioned you: out of the feed when it holds it, else resolved.
  const openPost = (at: PostCoords) => {
    void (async () => {
      const post = client
        ? await postAt(at, entries, (t) =>
            makePortalResolver(client, heldChannels()).resolve(t),
          )
        : null
      if (post) onOpenEntry(post)
    })().catch((e) => console.warn('could not open the post:', e))
  }

  // The post a mention in a post names, as the feed holds it, for what the row quotes.
  const mentioningPost = (item: ActivityItem): FeedEntry | undefined =>
    item.post
      ? entries.find(
          (e) =>
            !e.repost &&
            !e.comment &&
            e.channel.channelID === item.post?.channelID &&
            e.item.publishedAt === item.post?.publishedAt,
        )
      : undefined

  // Where pressing a row goes. A follow is about the person, so it opens them; everything
  // else opens what it was done to — the comment, for a comment or a mention or anything
  // done to one of yours — and never the person, even when that thing cannot be found.
  const open = (item: ActivityItem): (() => void) | undefined => {
    if (item.kind === 'follow') return undefined
    if (item.kind === 'mention' && item.post) {
      const { didDht, channelID, publishedAt } = item.post
      return publishedAt
        ? () => openPost({ didDht, channelID, publishedAt })
        : () => {}
    }
    const mine = comments.get(item.subject)
    if (item.kind === 'comment' || item.kind === 'mention') {
      const record = item.record as CommentRecord | undefined
      if (!record) return () => {}
      // A record that names its post says where it was. One that does not is old, and is
      // found the way it always was: on your own post, or under your own comment.
      const at = postOf(record) ?? (mine ? postOf(mine.record) : null)
      const onOwnPost = posts.get(mine ? mine.postSubject : item.subject)
      return () => openComment(record, at, onOwnPost)
    }
    if (mine) {
      const onOwnPost = posts.get(mine.postSubject)
      return () => openComment(mine.record, postOf(mine.record), onOwnPost)
    }
    const entry = posts.get(item.subject)
    return entry ? () => onOpenEntry(entry) : () => {}
  }

  return (
    <div className="space-y-3">
      <h2 className="text-sm font-semibold text-neutral-900">Activity</h2>
      {page === null ? (
        <p className="text-sm text-neutral-500">Loading…</p>
      ) : page.items.length === 0 ? (
        <p className="text-sm text-neutral-500">
          Nothing yet. Likes, pins, reposts, comments and follows on what you
          make, and mentions of you, show up here.
        </p>
      ) : (
        <div className="divide-y divide-neutral-100 -mx-2">
          {page.items.map((item) => {
            const isNew = item.unread || newOnArrival.has(itemKey(item))
            const comment = comments.get(item.subject)
            return (
              <div key={itemKey(item)} className={isNew ? 'bg-neutral-50' : ''}>
                <PersonRow
                  didDht={item.actor}
                  via={describe(
                    item,
                    mentioningPost(item) ??
                      posts.get(comment ? comment.postSubject : item.subject),
                    comment,
                    channelNames,
                  )}
                  onHandleClick={onHandleClick}
                  onOpen={open(item)}
                  action={
                    isNew ? (
                      <span
                        title="New since you last looked"
                        className="block size-1.5 rounded-full bg-neutral-900"
                      />
                    ) : undefined
                  }
                />
              </div>
            )
          })}
        </div>
      )}
      {page && page.total > page.items.length && (
        <button
          type="button"
          onClick={() => setLimit((l) => l + PAGE)}
          className="px-3 py-1.5 text-xs font-medium text-neutral-700 bg-neutral-100 hover:bg-neutral-200 rounded-full transition-colors cursor-pointer"
        >
          Show more
        </button>
      )}
    </div>
  )
}
