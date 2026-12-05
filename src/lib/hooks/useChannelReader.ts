import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { notReady, useFeedStore } from '../../stores/feed'
import { readChannels } from '../../stores/reading'
import { makeCuratorChannelReader } from '../channelLocator'

// The feed's channel reader, injected from App rather than built by the feed store, which
// keeps the feed store off the auth store (auth imports feed, so the reverse would be
// circular). Every read is the Curator's (`read: 'channel'`); until it can answer — no
// Sia session yet, the doc not restored, or signed out — reads reject as not ready.
//
// notReady is shared with the feed store (same identity) so refresh can detect a
// racing boot-time load and skip it rather than flash a not-initialized error.

export function useChannelReader() {
  const connected = useAuthStore((s) => s.step === 'connected')
  // The Curator answers channel reads only once the doc is restored: before that it does
  // not know which channels are this identity's, and on desktop it may not be running yet.
  const restored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    const feed = useFeedStore.getState()
    if (!connected || !restored) {
      feed.setChannelReader(notReady)
      return
    }
    // The Curator reads each channel: from what it holds, or the network when nothing is
    // held or a person asked to refresh (`makeCuratorChannelReader`).
    feed.setChannelReader(makeCuratorChannelReader())
    // HomeFeed's first load fires as a child effect, which React runs BEFORE
    // this App-level parent effect — so on the connect commit it can read with
    // the not-ready placeholder and error out. Now that the reader is live,
    // re-run the load so those reads resolve, rather than sitting on the
    // boot-race error until a manual refresh. Fresh onboarding has no
    // subscriptions, so the guard skips the extra load there.
    const subs = readChannels()
    if (subs.length > 0) feed.refresh(subs)
    return () => useFeedStore.getState().setChannelReader(notReady)
  }, [connected, restored])
}
