import { useEffect, useMemo } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { postKey, usePendingStore } from '../../stores/pending'
import { read, readCollections } from '../api'
import { openDocs, subscribeDocChanges } from '../docs'

// The commands the Curator has accepted and not finished, kept current from it — the same
// shape as `useSettings`. A command made on another device of this identity arrives here
// as soon as its record syncs, so every device shows the same work in progress.

/** Read the Curator's pending commands into the store now, and again whenever the
 *  collection they live in moves. Returns what stops it. */
export function keepPendingCurrent(appKeyHex: string): () => void {
  let stopped = false
  let unsub: (() => void) | undefined

  const load = async () => {
    try {
      const answer = await read({ read: 'pending' })
      if (stopped) return
      if (answer.ok) {
        usePendingStore.getState().apply(answer.ok)
        return
      }
      console.warn('pending: could not read:', answer.error.message)
    } catch (e) {
      // The last answer stands; the next change reads again.
      console.warn('pending: could not read:', e)
    }
  }

  void (async () => {
    await openDocs(appKeyHex)
    const watched = new Set(await readCollections({ read: 'pending' }))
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

/** `keepPendingCurrent`, from the moment the doc is restored until the session ends. A
 *  pending record is restored with the rest of core, so reading before that would show an
 *  empty list that is only empty because the restore has not landed. */
export function usePending() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const client = useAuthStore((s) => s.client)
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    if (!client || !storedKeyHex || !docRestored) return
    return keepPendingCurrent(storedKeyHex)
  }, [client, storedKeyHex, docRestored])
}

/** The posts this identity is deleting, keyed by `postKey`. A feed leaves them out from
 *  the moment the delete is accepted, though the Curator takes seconds or longer to finish:
 *  your own acts are instant for you. */
export function useDeletingPosts(): ReadonlySet<string> {
  const commands = usePendingStore((s) => s.commands)
  return useMemo(
    () =>
      new Set(
        commands
          .filter((c) => c.verb === 'delete-post')
          .map((c) => postKey(c.channelID, c.publishedAt)),
      ),
    [commands],
  )
}
