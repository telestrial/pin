import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { useFeedStore } from '../../stores/feed'
import { readChannels } from '../../stores/reading'
import { readOwnManifest } from '../channelLocator'
import { openDocs, subscribeDocChanges } from '../docs'

// The feed follows what the Curator commits to this identity's own channels.
//
// A post published, deleted, or circulated by a Curator command lands as a new manifest in
// the owned channel's record (`channel/<id>`), written by whichever instance finished it.
// The feed reads an owned channel fresh from the network otherwise, so without this a post
// would show only on the next refresh — or never, on a device that did not make it.

/** The collection owned manifests live in (`own_manifest::OWN_MANIFEST_COLLECTION`). */
const OWN_COLLECTION = 'channel'

/** Put an owned channel's manifest, as the doc now holds it, into the feed. */
async function reflectOwn(appKeyHex: string, channelID: string): Promise<void> {
  const owned = useAuthStore
    .getState()
    .myChannels.find((c) => c.channelID === channelID)
  if (!owned) return
  const manifest = await readOwnManifest(appKeyHex, channelID, owned.channelKey)
  if (!manifest) return
  const feed = useFeedStore.getState()
  const read = readChannels().find((c) => c.channelID === channelID)
  if (read) feed.applyManifest(read, manifest)
  else feed.setManifest(channelID, manifest)
}

/** Follow owned manifests from `appKeyHex`'s doc until stopped. Answers what stops it. */
export function followOwnManifests(appKeyHex: string): () => void {
  let unsub: (() => void) | undefined
  let stopped = false
  void (async () => {
    await openDocs(appKeyHex)
    if (stopped) return
    unsub = subscribeDocChanges(({ collection, rkey }) => {
      if (collection === OWN_COLLECTION && rkey) {
        void reflectOwn(appKeyHex, rkey).catch((e) =>
          console.warn('own manifest: could not read:', e),
        )
      }
    })
  })()
  return () => {
    stopped = true
    unsub?.()
  }
}

/** `followOwnManifests`, once the doc is restored. */
export function useOwnManifests() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')
  useEffect(() => {
    if (!storedKeyHex || !docRestored) return
    return followOwnManifests(storedKeyHex)
  }, [storedKeyHex, docRestored])
}
