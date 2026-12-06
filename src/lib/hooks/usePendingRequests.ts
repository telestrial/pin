// The requests waiting on this identity, per private channel it owns, kept current with the
// doc.
//
// One read for every channel, behind both the Requests panel and the count beside each
// channel in the sidebar, so the number and the list cannot disagree. Who is waiting is the
// Curator's rule (the `requests` read).

import { useEffect, useState } from 'react'
import { useAuthStore } from '../../stores/auth'
import { type JoinRequest, readRequests } from '../access'
import { readCollections } from '../api'
import { openDocs, subscribeDocChanges } from '../docs'

/** Pending requests per owned private channel, null until read. */
export function usePendingRequests(): Map<string, JoinRequest[]> | null {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const ownsPrivate = useAuthStore((s) =>
    s.myChannels.some((c) => c.visibility === 'private'),
  )
  const [held, setHeld] = useState<Map<string, JoinRequest[]> | null>(null)

  useEffect(() => {
    if (!storedKeyHex || !ownsPrivate) {
      setHeld(null)
      return
    }
    let cancelled = false
    let unsub: (() => void) | undefined
    const load = async () => {
      try {
        const waiting = await readRequests()
        if (!cancelled) setHeld(new Map(Object.entries(waiting)))
      } catch {
        // A read that fails leaves the last answer standing.
      }
    }
    void (async () => {
      await openDocs(storedKeyHex)
      const watched = await readCollections({ read: 'requests' })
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
  }, [storedKeyHex, ownsPrivate])

  return held
}
