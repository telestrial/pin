import type { FeedEntry } from '../../core/feed'
import type { ItemRef } from '../../core/types'
import type { ThreadEntry } from '../../lib/channelConversations'
import { useItemBlobURL } from '../../lib/hooks/useItemBytes'
import type { PinInput } from '../../stores/pin'
import { ReaderPage } from './ReaderPage'

export function ReadVideo({
  item,
  channelName,
  onBack,
  backLabel,
  sidebar,
  rightSidebar,
  pinInput,
  entry,
  onHandleClick,
  onOpenComment,
}: {
  item: ItemRef
  channelName: string
  onBack: () => void
  backLabel: string
  sidebar: React.ReactNode
  rightSidebar: React.ReactNode
  pinInput: PinInput
  // The feed entry this page was opened from, when there was one. Carries what
  // the pin input does not: whether the post can be circulated, and by whom.
  entry?: FeedEntry
  /** Opening whoever wrote a comment: a commenter is a person, not a channel. */
  onHandleClick?: (handle: string) => void
  /** Opening one comment's own page, where its replies are. */
  onOpenComment?: (comment: ThreadEntry) => void
}) {
  const { url: videoURL, error } = useItemBlobURL(
    item.itemURL,
    item.mimeType,
    item.contentHash,
  )

  return (
    <ReaderPage
      onBack={onBack}
      backLabel={backLabel}
      sidebar={sidebar}
      rightSidebar={rightSidebar}
      pinInput={pinInput}
      entry={entry}
      onHandleClick={onHandleClick}
      onOpenComment={onOpenComment}
    >
      <header className="space-y-1">
        {item.title && (
          <h1 className="text-2xl font-semibold text-neutral-900 wrap-break-word">
            {item.title}
          </h1>
        )}
        <p className="text-xs text-neutral-500">
          {channelName} ·{' '}
          {new Date(item.publishedAt).toLocaleString(undefined, {
            dateStyle: 'medium',
            timeStyle: 'short',
          })}
        </p>
      </header>

      {error ? (
        <p className="text-red-600 text-sm wrap-break-word">{error}</p>
      ) : videoURL === null ? (
        <p className="text-neutral-500 text-sm">Loading…</p>
      ) : (
        // biome-ignore lint/a11y/useMediaCaption: user-uploaded video has no caption track to provide
        <video
          src={videoURL}
          controls
          className="w-full rounded-lg border border-neutral-200 bg-black"
        />
      )}
    </ReaderPage>
  )
}
