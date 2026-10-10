// The Activity list, kept current: read on mount and again whenever one of the collections
// it is derived from changes. Push for speed, pull for truth — the read on mount covers a
// desktop whose Curator moved things while the window was hidden.

import { useEffect, useState } from 'react'
import { useAuthStore } from '../../stores/auth'
import {
  type ActivityPage,
  activityCollections,
  readActivity,
} from '../activity'
import { subscribeDocChanges } from '../docs'

/** The first `limit` items of Activity and its totals, or null until read. A limit of zero
 *  is the counts alone, which is what the sidebar asks for. */
export function useActivity(limit: number): ActivityPage | null {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const [page, setPage] = useState<ActivityPage | null>(null)

  useEffect(() => {
    if (!storedKeyHex) {
      setPage(null)
      return
    }
    let cancelled = false
    let unsub: (() => void) | undefined
    const load = async () => {
      try {
        const next = await readActivity(storedKeyHex, 0, limit)
        if (!cancelled) setPage(next)
      } catch {
        // A read that fails leaves the last answer standing.
      }
    }
    void (async () => {
      const watched: string[] = await activityCollections().catch(() => [])
      if (cancelled) return
      unsub = subscribeDocChanges(({ collection }) => {
        if (watched.includes(collection)) void load()
      })
      await load()
    })()
    return () => {
      cancelled = true
      unsub?.()
    }
  }, [storedKeyHex, limit])

  return page
}
