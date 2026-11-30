import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { usePinStore } from '../../stores/pin'
import { read, readCollections } from '../api'
import { openDocs, subscribeDocChanges } from '../docs'

// What this identity keeps, kept current from the Curator.
//
// The Curator is the only writer of pin records; this reads its answer into the pin store
// and reads again whenever a pin record moves — from a command finishing here, or synced in
// from another device.

/** Read the Curator's pins into the pin store now, and again whenever one moves. Returns
 *  what stops it. */
export function keepPinsCurrent(appKeyHex: string): () => void {
  let stopped = false
  let unsub: (() => void) | undefined

  const load = async () => {
    try {
      const answer = await read({ read: 'pins' })
      if (stopped) return
      if (answer.ok) {
        usePinStore.getState().applyPins(answer.ok)
        return
      }
      console.warn('pins: could not read:', answer.error.message)
    } catch (e) {
      // The last answer stands; the next change reads again.
      console.warn('pins: could not read:', e)
    }
  }

  void (async () => {
    await openDocs(appKeyHex)
    const watched = new Set(await readCollections({ read: 'pins' }))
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

/** `keepPinsCurrent`, from the moment the doc is restored until the session ends: before it,
 *  the doc holds none of this identity's pins and an empty answer would read as none kept. */
export function usePins() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    if (!storedKeyHex || !docRestored) return
    return keepPinsCurrent(storedKeyHex)
  }, [storedKeyHex, docRestored])
}
