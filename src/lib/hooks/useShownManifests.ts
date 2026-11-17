// Telling portal resolution what a page is showing.
//
// Home's reposts resolve because the feed store holds every manifest it reads. A page that
// shows a channel the feed does not hold — one only browsed, or the channels on somebody's
// profile — registers those manifests here while it is mounted, so the same pass resolves
// their reposts into the same cache and every list renders them by the same rule.

import { useEffect, useId } from 'react'
import type { ChannelManifest } from '../../core/types'
import { useFeedStore } from '../../stores/feed'

/** Registers `manifests`, keyed by channel, for as long as the calling component is
 *  mounted. Pass a memoised record: a new object re-registers. */
export function useShownManifests(manifests: Record<string, ChannelManifest>) {
  const page = useId()
  useEffect(() => {
    const { show, unshow } = useFeedStore.getState()
    if (Object.keys(manifests).length === 0) unshow(page)
    else show(page, manifests)
  }, [page, manifests])
  useEffect(() => () => useFeedStore.getState().unshow(page), [page])
}
