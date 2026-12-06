import { useEffect, useRef, useState } from 'react'
import type { FeedEntry } from '../../core/feed'
import type { ItemRef } from '../../core/types'
import type { ThreadEntry } from '../../lib/channelConversations'
import { formatBytes } from '../../lib/format'
import { downloadItem } from '../../lib/sia'
import { useAuthStore } from '../../stores/auth'
import type { PinInput } from '../../stores/pin'
import { ReaderPage } from './ReaderPage'

export function ReadFile({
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
  const connected = useAuthStore((s) => s.step === 'connected')
  const [downloading, setDownloading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const blobURLRef = useRef<string | null>(null)

  const filename = item.filename ?? `${item.title || 'download'}.bin`

  useEffect(() => {
    return () => {
      if (blobURLRef.current) URL.revokeObjectURL(blobURLRef.current)
    }
  }, [])

  async function handleDownload() {
    if (!connected || downloading) return
    setError(null)
    setDownloading(true)
    try {
      const bytes = await downloadItem(item.itemURL)
      const blob = new Blob([bytes as BlobPart], {
        type: item.mimeType || 'application/octet-stream',
      })
      if (blobURLRef.current) URL.revokeObjectURL(blobURLRef.current)
      const url = URL.createObjectURL(blob)
      blobURLRef.current = url
      const a = document.createElement('a')
      a.href = url
      a.download = filename
      a.click()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Failed to download')
    } finally {
      setDownloading(false)
    }
  }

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
        <h1 className="text-2xl font-semibold text-neutral-900 wrap-break-word">
          {item.title || filename}
        </h1>
        <p className="text-xs text-neutral-500">
          {channelName} ·{' '}
          {new Date(item.publishedAt).toLocaleString(undefined, {
            dateStyle: 'medium',
            timeStyle: 'short',
          })}
        </p>
      </header>

      <div className="px-4 py-4 bg-neutral-50 rounded-lg border border-neutral-200 space-y-4">
        <dl className="text-sm space-y-1">
          <div className="flex gap-3">
            <dt className="text-neutral-500 w-20 shrink-0">Filename</dt>
            <dd className="text-neutral-900 wrap-break-word">{filename}</dd>
          </div>
          <div className="flex gap-3">
            <dt className="text-neutral-500 w-20 shrink-0">Type</dt>
            <dd className="text-neutral-900 wrap-break-word">
              {item.mimeType || 'application/octet-stream'}
            </dd>
          </div>
          <div className="flex gap-3">
            <dt className="text-neutral-500 w-20 shrink-0">Size</dt>
            <dd className="text-neutral-900">{formatBytes(item.byteSize)}</dd>
          </div>
        </dl>

        <button
          type="button"
          onClick={handleDownload}
          disabled={downloading}
          className="w-full px-4 py-2.5 bg-green-600 hover:bg-green-700 disabled:bg-neutral-200 disabled:text-neutral-400 text-white text-sm font-medium rounded-lg transition-colors"
        >
          {downloading ? 'Downloading from Sia…' : 'Download'}
        </button>

        {error && (
          <p className="text-red-600 text-sm wrap-break-word">{error}</p>
        )}
      </div>
    </ReaderPage>
  )
}
