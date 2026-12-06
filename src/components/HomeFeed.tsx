import { useEffect, useMemo } from 'react'
import type { FeedEntry } from '../core/feed'
import { viewFeed } from '../core/feedView'
import { withPublishing } from '../core/publishing'
import { useModeration } from '../lib/hooks/useModeration'
import { useDeletingPosts, usePublishing } from '../lib/hooks/usePending'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useReadChannels } from '../stores/reading'
import { FeedList } from './FeedList'

// Home: what reaches you from everything you read, as one list.

export function HomeFeed({
  onItemClick,
  onChannelClick,
  onHandleClick,
  onErrorClick,
  onEditPost,
}: {
  onItemClick: (entry: FeedEntry) => void
  onChannelClick: (authorHandle: string, channelID: string) => void
  onHandleClick: (handle: string) => void
  onErrorClick?: () => void
  /** Opening the editor for one of your own posts, from its ⋯. */
  onEditPost?: (entry: FeedEntry) => void
}) {
  const subscriptions = useReadChannels()
  const sortOrder = useAuthStore((s) => s.feedSortOrder)
  const entries = useFeedStore((s) => s.entries)
  const errors = useFeedStore((s) => s.errors)
  const loading = useFeedStore((s) => s.loading)
  const lastRefreshedAt = useFeedStore((s) => s.lastRefreshedAt)
  const refresh = useFeedStore((s) => s.refresh)
  const moderation = useModeration()
  const deleting = useDeletingPosts()
  const publishing = usePublishing()

  useEffect(() => {
    if (lastRefreshedAt === null) {
      refresh(subscriptions)
    }
  }, [lastRefreshedAt, refresh, subscriptions])

  // Home is where things reach you, so it leaves out what you muted — see `hideMuted`.
  const sortedEntries = useMemo(
    () =>
      viewFeed(withPublishing(entries, publishing), moderation, {
        order: sortOrder,
        hideMuted: true,
        deleting,
      }),
    [entries, publishing, sortOrder, moderation, deleting],
  )

  return (
    <FeedList
      entries={sortedEntries}
      emptyText="No items yet from what you watch."
      loading={loading}
      onRefresh={() => refresh(subscriptions, true)}
      notice={
        errors.length > 0 && (
          <button
            type="button"
            onClick={onErrorClick}
            disabled={!onErrorClick}
            className="block w-full text-left px-3 py-2 bg-red-50 border border-red-200 rounded-lg text-red-800 text-xs space-y-1 enabled:hover:bg-red-100 enabled:cursor-pointer transition-colors"
          >
            <p className="font-medium flex items-center justify-between gap-2">
              <span>
                {errors.length} channel{errors.length === 1 ? '' : 's'} failed
                to load
              </span>
              {onErrorClick && (
                <span className="text-red-600 font-normal">Manage →</span>
              )}
            </p>
            <ul className="space-y-0.5">
              {errors.map((e) => (
                <li
                  key={`${e.authorHandle}/${e.channelID}`}
                  className="wrap-break-word"
                >
                  {e.label || `${e.authorHandle}/${e.channelID}`}: {e.error}
                </li>
              ))}
            </ul>
          </button>
        )
      }
      onItemClick={onItemClick}
      onChannelClick={onChannelClick}
      onHandleClick={onHandleClick}
      onEditPost={onEditPost}
    />
  )
}
