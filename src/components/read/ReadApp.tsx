import { useEffect, useMemo, useRef } from 'react'
import type { FeedEntry } from '../../core/feed'
import type { ItemRef } from '../../core/types'
import { installAppBridge } from '../../lib/appBridge'
import type { ThreadEntry } from '../../lib/channelConversations'
import { APP_SANDBOX } from '../../lib/constants'
import { useItemBytes } from '../../lib/hooks/useItemBytes'
import type { PinInput } from '../../stores/pin'
import { ReaderPage } from './ReaderPage'

export function ReadApp({
  item,
  channelName,
  onBack,
  backLabel,
  sidebar,
  rightSidebar,
  pinInput,
  entry,
  onEdit,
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
  onEdit?: () => void
  /** Opening whoever wrote a comment: a commenter is a person, not a channel. */
  onHandleClick?: (handle: string) => void
  /** Opening one comment's own page, where its replies are. */
  onOpenComment?: (comment: ThreadEntry) => void
}) {
  const iframeRef = useRef<HTMLIFrameElement>(null)
  const { bytes, error } = useItemBytes(item.itemURL, item.contentHash)
  const html = useMemo(
    () => (bytes ? new TextDecoder().decode(bytes) : null),
    [bytes],
  )

  useEffect(() => {
    return installAppBridge(() => iframeRef.current, item.id)
  }, [item.id])

  function enterFullscreen() {
    iframeRef.current?.requestFullscreen?.()
  }

  return (
    <ReaderPage
      onBack={onBack}
      backLabel={backLabel}
      sidebar={sidebar}
      rightSidebar={rightSidebar}
      pinInput={pinInput}
      entry={entry}
      onEdit={onEdit}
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
      ) : html === null ? (
        <p className="text-neutral-500 text-sm">Loading…</p>
      ) : (
        <div className="space-y-2">
          <iframe
            ref={iframeRef}
            title={item.title || 'app'}
            srcDoc={html}
            sandbox={APP_SANDBOX}
            allow="fullscreen"
            className="w-full aspect-4/3 rounded-lg border border-neutral-200 bg-white"
          />
          <div className="flex justify-end">
            <button
              type="button"
              onClick={enterFullscreen}
              className="text-xs text-neutral-500 hover:text-neutral-900 transition-colors underline underline-offset-2"
            >
              Fullscreen
            </button>
          </div>
        </div>
      )}
    </ReaderPage>
  )
}
