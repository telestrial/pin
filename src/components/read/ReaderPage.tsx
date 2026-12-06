import type { ReactNode } from 'react'
import type { FeedEntry } from '../../core/feed'
import type { ThreadEntry } from '../../lib/channelConversations'
import type { PinInput } from '../../stores/pin'
import { CommentThread } from '../engagement/CommentThread'
import { EngagementRow } from '../engagement/EngagementRow'
import { PostMenu } from '../PostMenu'

// The page a post opens on, whatever it holds. Each reader draws the post itself; the
// frame around it is this one — the sidebars, the card, the Back pill, the post's ⋯, the
// gestures under the post, and the conversation under that — so a change to how a post's page works is made once rather
// than six times.

export function ReaderPage({
  onBack,
  backLabel,
  sidebar,
  rightSidebar,
  pinInput,
  entry,
  onEdit,
  onHandleClick,
  onOpenComment,
  children,
}: {
  onBack: () => void
  backLabel: string
  sidebar: ReactNode
  rightSidebar: ReactNode
  pinInput: PinInput
  /** The feed entry this page was opened from. The ⋯ needs it to know whose post it is. */
  entry?: FeedEntry
  /** Editing this post, when it is yours and the composer can write it. */
  onEdit?: () => void
  onHandleClick?: (handle: string) => void
  /** Opening one comment's own page, where its replies are. */
  onOpenComment?: (comment: ThreadEntry) => void
  /** The post. */
  children: ReactNode
}) {
  return (
    <div className="flex-1 p-6 lg:min-h-0">
      <div className="flex flex-col gap-6 lg:h-full lg:min-h-0 lg:flex-row lg:items-start">
        {sidebar}
        <div className="flex-1 min-w-0 space-y-6 lg:max-h-full lg:overflow-y-auto">
          <article className="bg-white border border-neutral-200 rounded-lg p-5 space-y-5">
            <div className="flex items-center justify-between gap-2">
              <button
                type="button"
                onClick={onBack}
                className="inline-flex items-center px-2.5 py-1 text-xs font-medium text-neutral-600 hover:text-neutral-900 bg-neutral-100 hover:bg-neutral-200 rounded-full transition-colors cursor-pointer"
              >
                {backLabel}
              </button>
              {entry && (
                <PostMenu entry={entry} onEdit={onEdit && (() => onEdit())} />
              )}
            </div>
            {children}
            {/* The gestures belong to the post, under it as under a row in the feed and
                under every comment. Up in the bar beside Back they read as page chrome. */}
            <EngagementRow input={pinInput} entry={entry} />
          </article>
          {/* Under the post, and only on a channel that takes comments — the component
            decides that for itself, so every reader page asks the same way. */}
          <CommentThread
            onHandleClick={onHandleClick}
            onOpenComment={onOpenComment}
            item={{
              channelID: pinInput.channel.channelID,
              publishedAt: pinInput.item.publishedAt,
              contentHash: pinInput.item.contentHash,
            }}
          />
        </div>
        {rightSidebar}
      </div>
    </div>
  )
}
