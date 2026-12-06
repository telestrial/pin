import { Recycle } from 'lucide-react'
import { useState } from 'react'
import type { FeedEntry } from '../core/feed'
import { type EntryVerdict, entryVerdict } from '../core/moderation'
import type { ItemRef } from '../core/types'
import { useIdentityName } from '../lib/hooks/useIdentityName'
import { useModeration } from '../lib/hooks/useModeration'
import { useShownAttachments } from '../lib/hooks/usePending'
import { postTarget } from '../lib/pins'
import { AttachmentGrid } from './AttachmentMedia'
import { CommentBody, ReplyingTo } from './engagement/CommentBody'
import { EngagementRow } from './engagement/EngagementRow'
import { PostMenu } from './PostMenu'
import { PostRow } from './PostRow'
import { FilePinButton } from './pin/FilePinButton'
import { RichBody } from './RichBody'
import { Withheld } from './Withheld'

// One post in a list, however it reached the list: written by the channel, circulated by
// somebody, or a circulated comment. Shared by every list of posts through `FeedList`,
// and by the storage page, which shows a channel's posts as they appear in the feed.

function PostBody({
  item,
  channelID,
  onHandleClick,
}: {
  item: ItemRef
  channelID: string
  onHandleClick: (handle: string) => void
}) {
  const attachments = useShownAttachments(
    channelID,
    item.publishedAt,
    item.attachments,
  )

  return (
    <>
      <RichBody
        body={item.summary ?? ''}
        facets={item.facets}
        onHandleClick={onHandleClick}
      />
      {attachments.length > 0 && (
        <AttachmentGrid
          attachments={attachments}
          pin={(a) => (
            <FilePinButton
              attachment={a}
              channelID={channelID}
              publishedAt={item.publishedAt}
            />
          )}
        />
      )}
    </>
  )
}

// Who put this post here, when it is not the channel that wrote it.
//
// Above the post rather than inside it, because everything below belongs to the original
// author — the name, the avatar, the body, the counts. This one line is the only part of
// a portal row that is about the person circulating it, and on their own channel page it
// is the only thing distinguishing a repost from something they wrote.
/** What a circulated comment was said under.
 *
 *  A comment lifted out of its thread is the decontextualised-quote problem — every
 *  microblog puts this line on a boosted reply for the same reason. Plain text rather than a
 *  link, because the row itself already opens the post it names and a second affordance to
 *  the same place is one to get wrong.
 */
function RepostedBy({
  repost,
  onHandleClick,
}: {
  repost: NonNullable<FeedEntry['repost']>
  onHandleClick: (handle: string) => void
}) {
  const { channel } = repost
  const identityName = useIdentityName(channel.authorDidDht ?? '')
  const name = channel.authorDidDht ? identityName : channel.authorHandle
  const id = channel.authorDidDht || channel.authorHandle
  if (!id) return null

  return (
    <div className="flex items-center gap-1.5 text-xs text-neutral-500 mb-1">
      <Recycle className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
      <span>Reposted by</span>
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation()
          onHandleClick(id)
        }}
        className="truncate hover:underline cursor-pointer"
      >
        @{name}
      </button>
    </div>
  )
}

/** What stands in for something circulated by somebody else that this identity muted or
 *  blocked: the line saying who circulated it, since that part is nobody muted, and then
 *  only that it is withheld. A muted one can be opened from here; a blocked one cannot. */
function WithheldRepost({
  verdict,
  repost,
  onShow,
  onHandleClick,
}: {
  verdict: Exclude<EntryVerdict, 'show' | 'hide'>
  repost: FeedEntry['repost']
  onShow: () => void
  onHandleClick: (handle: string) => void
}) {
  return (
    <div className="py-4">
      {repost && <RepostedBy repost={repost} onHandleClick={onHandleClick} />}
      <Withheld verdict={verdict} onShow={onShow} />
    </div>
  )
}

export function FeedRow({
  entry,
  onItemClick,
  onChannelClick,
  onHandleClick,
  onEditPost,
}: {
  entry: FeedEntry
  onItemClick: (entry: FeedEntry) => void
  onChannelClick: (authorHandle: string, channelID: string) => void
  onHandleClick: (handle: string) => void
  /** Opening the editor for one of your own posts. */
  onEditPost?: (entry: FeedEntry) => void
}) {
  const { item, channel } = entry
  const moderation = useModeration()
  const verdict = entryVerdict(entry, moderation)
  const [shown, setShown] = useState(false)

  if (verdict === 'blocked' || (verdict === 'muted' && !shown)) {
    return (
      <li>
        <WithheldRepost
          verdict={verdict}
          repost={entry.repost}
          onShow={() => setShown(true)}
          onHandleClick={onHandleClick}
        />
      </li>
    )
  }

  // A circulated COMMENT is a comment row, not a post row with something under it: what was
  // circulated is the remark, so the remark is the row and the post it was made on becomes
  // the context line beneath the header. Twitter's shape, and the one that follows from a
  // comment being post-shaped everywhere else.
  if (entry.comment) {
    const post = { channelID: channel.channelID, publishedAt: item.publishedAt }
    return (
      <li>
        <PostRow
          identity={{ kind: 'person', didDht: entry.comment.actor }}
          at={entry.comment.createdAt}
          above={
            entry.repost && (
              <RepostedBy repost={entry.repost} onHandleClick={onHandleClick} />
            )
          }
          onOpen={() => onItemClick(entry)}
          onOpenPerson={onHandleClick}
        >
          <ReplyingTo name={channel.name} />
          <CommentBody
            comment={entry.comment}
            post={post}
            onHandleClick={onHandleClick}
          />
        </PostRow>
      </li>
    )
  }

  // On its way: shown once its files are up, with nothing to open or gesture at until its channel
  // holds it — the gestures would name a post nobody else can read yet.
  if (entry.publishing) {
    return (
      <li>
        <PostRow
          identity={{ kind: 'channel', channel }}
          at={item.publishedAt}
          onOpenChannel={(c) => onChannelClick(c.authorHandle, c.channelID)}
          onOpenPerson={onHandleClick}
        >
          <PostBody
            item={item}
            channelID={channel.channelID}
            onHandleClick={onHandleClick}
          />
          <p className="text-xs text-neutral-500">Publishing…</p>
        </PostRow>
      </li>
    )
  }

  return (
    <li>
      <PostRow
        identity={{ kind: 'channel', channel }}
        at={item.publishedAt}
        editedAt={item.editedAt}
        above={
          entry.repost && (
            <RepostedBy repost={entry.repost} onHandleClick={onHandleClick} />
          )
        }
        onOpen={() => onItemClick(entry)}
        onOpenChannel={(c) => onChannelClick(c.authorHandle, c.channelID)}
        onOpenPerson={onHandleClick}
        menu={<PostMenu entry={entry} onEdit={onEditPost} />}
      >
        <PostBody
          item={item}
          channelID={channel.channelID}
          onHandleClick={onHandleClick}
        />
        <EngagementRow
          entry={entry}
          input={{
            item,
            channel: {
              authorHandle: channel.authorHandle,
              channelID: channel.channelID,
              name: channel.name,
            },
            target: postTarget(channel.channelID, item.publishedAt),
          }}
        />
      </PostRow>
    </li>
  )
}
