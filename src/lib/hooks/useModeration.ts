// Who this identity has muted and blocked, kept current: read on mount and again whenever
// one of the lists' collections changes, which includes a mute or block made on another
// instance arriving by sync.

import { useEffect, useState } from 'react'
import { useAuthStore } from '../../stores/auth'
import { subscribeDocChanges } from '../docs'
import {
  type Moderation,
  moderationCollections,
  readModeration,
} from '../moderation'

/** The lists, or null until read. */
export function useModeration(): Moderation | null {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const [held, setHeld] = useState<Moderation | null>(null)

  useEffect(() => {
    if (!storedKeyHex) {
      setHeld(null)
      return
    }
    let cancelled = false
    let unsub: (() => void) | undefined
    const load = async () => {
      try {
        const next = await readModeration(storedKeyHex)
        if (!cancelled) setHeld(next)
      } catch {
        // A read that fails leaves the last answer standing.
      }
    }
    void (async () => {
      const watched: string[] = await moderationCollections().catch(() => [])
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
  }, [storedKeyHex])

  return held
}
