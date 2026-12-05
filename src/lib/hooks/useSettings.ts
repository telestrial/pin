import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { read, readCollections } from '../api'
import { openDocs, subscribeDocChanges } from '../docs'

// This identity's settings, kept current from the Curator.
//
// The Curator holds them and is the only writer; this reads its answer and puts it in the
// auth store, then reads again whenever a record it is assembled from moves — here, from a
// command, or synced in from another device. Nothing is kept anywhere else, so there is no
// second copy to fall out of step with the first, and no guard needed to referee the two.
//
// NOT LOADED IS NOT EMPTY. Until the doc holds this identity's state the Curator answers
// not-loaded, and the store stays unloaded rather than empty. The marker the restore writes
// is one of the collections watched, so its landing is what brings the first answer.

/** Read the Curator's settings into the auth store now, and again whenever a record they
 *  are assembled from moves. Returns what stops it. */
export function keepSettingsCurrent(appKeyHex: string): () => void {
  let stopped = false
  let unsub: (() => void) | undefined

  const load = async () => {
    try {
      const answer = await read({ read: 'settings' })
      if (stopped) return
      if (answer.ok) {
        useAuthStore.getState().applySettings(answer.ok)
        return
      }
      if (answer.error.kind !== 'not-loaded')
        console.warn('settings: could not read:', answer.error.message)
    } catch (e) {
      // The last answer stands; the next change reads again.
      console.warn('settings: could not read:', e)
    }
  }

  void (async () => {
    await openDocs(appKeyHex)
    const watched = new Set(await readCollections({ read: 'settings' }))
    if (stopped) return
    unsub = subscribeDocChanges(({ collection }) => {
      if (watched.has(collection)) void load()
    })
    await load()
  })()

  return () => {
    stopped = true
    unsub?.()
  }
}

/** `keepSettingsCurrent`, from the moment the doc is restored until the session ends. */
export function useSettings() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const connected = useAuthStore((s) => s.step === 'connected')
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    if (!connected || !storedKeyHex || !docRestored) return
    return keepSettingsCurrent(storedKeyHex)
  }, [connected, storedKeyHex, docRestored])
}
