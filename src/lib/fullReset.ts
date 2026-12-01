import { call } from './api'
import { inTauri } from './openExternal'

// Delete everything and return to the welcome screen. The Curator empties this identity's
// Sia scope first (`reset-account`) and answers only once a listing finds nothing left; the
// device is cleared after that and only after that, so landing at the welcome screen means
// the account really is gone. A reset that could not finish clears nothing and says why,
// and running it again picks up what is left. (DHT records are not deleted; they lapse once
// nothing re-signs them.)
export async function fullReset(): Promise<void> {
  const answer = await call({ verb: 'reset-account' })
  if (answer.error) throw new Error(answer.error.message)
  console.log('full reset: Sia', answer.ok)

  // The Curator's replica lives outside the webview, so none of the clearing below
  // reaches it. Left in place, restoring the same recovery phrase reopens the same
  // namespace with the old records still there — channels that no longer exist, and
  // publish pointers naming Sia objects this reset has just deleted — which then ride
  // along in every new snapshot. Do it AFTER the Sia wipe, which needs the Curator,
  // and BEFORE the reload, which would otherwise restart the Curator on the old store.
  await resetCuratorStore()

  try {
    localStorage.clear()
  } catch {}
  try {
    sessionStorage.clear()
  } catch {}
  await clearAllIndexedDB()

  location.reload()
}

/** Ask for the typed confirmation, then reset. Resolves false when declined; otherwise
 *  the page reloads and nothing after this runs. */
export async function confirmFullReset(): Promise<boolean> {
  const confirmation = window.prompt(
    'FULL RESET permanently deletes everything — every channel, post, file, ' +
      'subscription, profile, and setting on Sia — and signs you out. This ' +
      'cannot be undone.\n\nType RESET to confirm.',
  )
  if (confirmation !== 'RESET') return false
  try {
    await fullReset()
  } catch (e) {
    window.alert(
      `The reset didn't finish: ${e instanceof Error ? e.message : String(e)}

Nothing on this device was cleared. Try again.`,
    )
    return false
  }
  return true
}

// Stop the Curator and delete its on-disk store. Desktop only — on web there's no
// native process, and the doc lives in memory that the reload clears anyway. The
// import is dynamic so @tauri-apps/api never enters the web bundle.
async function resetCuratorStore(): Promise<void> {
  if (!inTauri()) return
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('curator_reset')
    console.log('full reset: curator store cleared')
  } catch (e) {
    console.warn('full reset: curator store clear failed', e)
  }
}

// Delete every IndexedDB database — item cache, action journal, etc.
// Chrome (our dev/test target) supports indexedDB.databases().
// A delete blocked by an open connection just resolves; the reload tears the
// connections down regardless.
async function clearAllIndexedDB(): Promise<void> {
  try {
    const dbs = (await indexedDB.databases()) ?? []
    await Promise.all(
      dbs.map((d) => (d.name ? deleteDB(d.name) : Promise.resolve())),
    )
  } catch (e) {
    console.warn('full reset: IndexedDB clear failed', e)
  }
}

function deleteDB(name: string): Promise<void> {
  return new Promise((resolve) => {
    const req = indexedDB.deleteDatabase(name)
    req.onsuccess = () => resolve()
    req.onerror = () => resolve()
    req.onblocked = () => resolve()
  })
}
