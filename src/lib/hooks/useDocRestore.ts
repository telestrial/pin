import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { read } from '../api'
import { openDocs, startRestoreLoop } from '../docs'

// Where putting this instance's doc back stands, as the Curator reports it.
//
// The restore is the Curator's (`pin_curator::restore`): it finds the snapshot (a pointer
// cached on this device, the settings locator, then this identity's own Sia scope), puts
// back what the doc lacks, marks the doc restored once core is back, then reads the index
// chunks. It also holds its own loops that publish current state until the doc is back, so
// nothing here guards anything. What the screens need is the answer: `docRestore` gates the
// reads that would show a doc not yet put back as empty, and `outdated` puts up the screen
// that offers a reset.
//
// Read again on a short timer until it settles, since only the core half moves a record
// (`restored/self`) a doc subscription could hear.

/** How often the status is read while the restore has not settled. */
const POLL_MS = 1_000

export function useDocRestore() {
  const connected = useAuthStore((s) => s.step === 'connected')
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)

  useEffect(() => {
    if (!connected || !storedKeyHex) return

    let cancelled = false
    let timer: ReturnType<typeof setTimeout> | null = null

    const poll = async () => {
      if (cancelled) return
      try {
        const answer = await read({ read: 'restore' })
        if (cancelled) return
        if (answer.error) throw new Error(answer.error.message)
        const view = answer.ok
        useCuratorStore.getState().set({
          docRestore: view.core,
          indexRestore: view.index,
          ...(view.lastError && { lastError: view.lastError }),
        })
        const settled =
          view.core === 'outdated' ||
          (view.core === 'ready' && view.index === 'ready')
        if (settled) return
      } catch (e) {
        if (cancelled) return
        console.warn('doc restore: status not read:', e)
      }
      timer = setTimeout(poll, POLL_MS)
    }

    void (async () => {
      try {
        await openDocs(storedKeyHex)
        if (cancelled) return
        await startRestoreLoop(storedKeyHex)
      } catch (e) {
        console.warn('doc restore: did not start:', e)
      }
      void poll()
    })()

    return () => {
      cancelled = true
      if (timer) clearTimeout(timer)
    }
  }, [connected, storedKeyHex])
}
