// Who this identity has muted and blocked.
//
// `useModerationSync` is mounted once, at the top of the app: it reads the lists once the
// doc is restored and again whenever one of their collections changes, which includes a
// mute or block made on another instance arriving by sync. Everything else reads the one
// copy it keeps.
//
// The restore is the gate, as it is for settings. On desktop the key is in hand the moment
// the app mounts, before the Curator has started, and a read then fails with nothing to
// make it read again; by the time the restore has answered, the Curator is up.

import { useEffect } from 'react'
import { withPending } from '../../core/moderation'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { useModerationStore } from '../../stores/moderation'
import { usePendingStore } from '../../stores/pending'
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
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    const { setModeration } = useModerationStore.getState()
    if (!storedKeyHex) {
      setModeration(null)
      return
    }
    if (!docRestored) return
    let cancelled = false
    let unsub: (() => void) | undefined
    // The lists as the Curator last answered, and with this identity's pending blocks and
    // unblocks laid over them: a block shows on the press, before its record is written.
    let read: Moderation | null = null
    const apply = () => {
      if (!cancelled && read)
        setModeration(withPending(read, usePendingStore.getState().commands))
    }
    const unsubPending = usePendingStore.subscribe(apply)
    const load = async () => {
      try {
        read = await readModeration(storedKeyHex)
        apply()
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
      unsubPending()
    }
  }, [storedKeyHex, docRestored])
}
