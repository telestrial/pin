import type { ReactNode } from 'react'
import type { FeedEntry } from '../core/feed'
import { useAuthStore } from '../stores/auth'
import { FeedRow } from './FeedRow'

// The one list of posts. Home, a channel page and a profile all render through it.
//
// They are the same feed over different sources, so everything about how a list looks and
// behaves lives here once: the order toggle, the refresh button, what loading and empty
// look like, and the rows. A surface hands over entries already put through `viewFeed`,
// and anything only it has goes in a slot — Home's failed-channel banner above the rows, a
// channel owner's dead reposts at the top of them. Paging, when it comes, comes here.

export function FeedList({
  entries,
  emptyText,
  loading = false,
  onRefresh,
  notice,
  leading,
  closed,
  onItemClick,
  onChannelClick,
  onHandleClick,
  onEditPost,
}: {
  /** What to show, in order — `viewFeed`'s output. */
  entries: FeedEntry[]
  /** Said when there is nothing to show and nothing loading. */
  emptyText: string
  /** A read is in flight. */
  loading?: boolean
  /** An explicit network read. Absent where the surface has none to offer. */
  onRefresh?: () => void
  /** Above the rows, e.g. which channels failed to load. */
  notice?: ReactNode
  /** Rows of the surface's own before the entries — `<li>`s, since they share the list. */
  leading?: ReactNode
  /** Said in place of the list when there is nothing this reader may see at all. */
  closed?: string
  onItemClick: (entry: FeedEntry) => void
  onChannelClick: (authorHandle: string, channelID: string) => void
  onHandleClick: (handle: string) => void
  /** Opening the editor for one of your own posts, from its ⋯. */
  onEditPost?: (entry: FeedEntry) => void
}) {
  const sortOrder = useAuthStore((s) => s.feedSortOrder)
  const setSortOrder = useAuthStore((s) => s.setFeedSortOrder)
  const empty = entries.length === 0 && !leading

  return (
    <div className="border border-neutral-200 rounded-lg bg-white p-4 space-y-4">
      <div className="flex items-center justify-between gap-3">
        <div
          className="flex gap-0.5 bg-neutral-100 rounded-md p-0.5"
          role="tablist"
          aria-label="Sort posts"
        >
          {(['newest', 'oldest'] as const).map((order) => {
            const active = sortOrder === order
            return (
              <button
                key={order}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => setSortOrder(order)}
                className={`px-2.5 py-1 text-xs font-medium rounded transition-colors cursor-pointer ${
                  active
                    ? 'bg-white text-neutral-900 shadow-sm'
                    : 'text-neutral-600 hover:text-neutral-900'
                }`}
              >
                {order === 'newest' ? 'Newest' : 'Oldest'}
              </button>
            )
          })}
        </div>
        {onRefresh && (
          <button
            type="button"
            // An explicit Refresh forces a network read. Anything less and this button
            // could only ever show what the background pass already cached.
            onClick={onRefresh}
            disabled={loading}
            className="relative px-2.5 py-1 text-xs font-medium text-neutral-700 hover:text-neutral-900 hover:bg-neutral-100 rounded transition-colors disabled:opacity-50 cursor-pointer"
          >
            <span className={loading ? 'invisible' : ''}>Refresh</span>
            {loading && (
              <span className="absolute inset-0 flex items-center justify-center">
                <span className="size-3 border-2 border-neutral-300 border-t-neutral-700 rounded-full animate-spin" />
              </span>
            )}
          </button>
        )}
      </div>

      {/* A read while rows are already showing: they stay, and this says newer ones may
          be on the way. The DHT is eventually consistent, so a just-published post can
          take a moment to appear. */}
      {loading && !empty && (
        <div className="flex items-center gap-2 text-xs text-neutral-500">
          <span className="size-3 border-2 border-neutral-300 border-t-neutral-600 rounded-full animate-spin" />
          Refreshing…
        </div>
      )}

      {notice}

      {closed ? (
        <p className="text-neutral-500 text-sm">{closed}</p>
      ) : empty ? (
        <p className="text-neutral-500 text-sm">
          {loading ? 'Loading…' : emptyText}
        </p>
      ) : (
        <ul className="divide-y divide-neutral-200/80">
          {leading}
          {entries.map((entry) => (
            <FeedRow
              // Logical row identity, not byte identity: contentHash collides for
              // empty-body posts (all encode to the same 0x20 placeholder). (channelID,
              // publishedAt) is the pair the rest of the system uses as logical-post
              // identity — preserved by editItem across edits and by repack across URL
              // swaps.
              key={`${entry.channel.channelID}:${entry.item.publishedAt}`}
              entry={entry}
              onItemClick={onItemClick}
              onChannelClick={onChannelClick}
              onHandleClick={onHandleClick}
              onEditPost={onEditPost}
            />
          ))}
        </ul>
      )}
    </div>
  )
}
