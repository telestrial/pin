// Who this identity has muted and blocked.
//
// `useModerationSync` is mounted once, at the top of the app: it reads the lists on mount
// and again whenever one of their collections changes, which includes a mute or block made
// on another instance arriving by sync. Everything else reads the one copy it keeps.

import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useModerationStore } from '../../stores/moderation'
import { subscribeDocChanges } from '../docs'
import {
  type Moderation,
  moderationCollections,
  readModeration,
} from '../moderation'

/** The lists, or null until read. */
export function useModeration(): Moderation | null {
  return useModerationStore((s) => s.moderation)
}

export function useModerationSync(): void {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)

  useEffect(() => {
    const { setModeration } = useModerationStore.getState()
    if (!storedKeyHex) {
      setModeration(null)
      return
    }
    let cancelled = false
    let unsub: (() => void) | undefined
    const load = async () => {
      try {
        const next = await readModeration(storedKeyHex)
        if (!cancelled) setModeration(next)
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
}
