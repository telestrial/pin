import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { readChannels } from '../../stores/reading'
import { applyCachedChannel, applyGoneVerdict } from '../channelRevalidate'
import { openDocs, startPullLoop, subscribeDocChanges } from '../docs'

// The frontend half of the Curator's pull loop.
//
// The loop itself is Rust now (crates/pin-curator), running in whichever engine this
// instance has — the native Curator on desktop, the wasm engine in a tab. It resolves
// each subscribed channel and writes the sealed manifest to `sub/<channelID>`. What it
// deliberately does NOT do is touch the feed: a loop that reached into the UI would
// only work while a UI existed, which is the thing that had to stop being true.
//
// So this hook does two small things. It starts the loop, and it turns a cached record
// into a feed update when one lands. That second job is why the change feed exists:
// without it, a pass would keep the cache warm and the screen would never know.
//
// The read is what fills the feed in. `applyIfChanged` no-ops when the manifest hasn't
// actually moved, so a quiet pass costs a decrypt and nothing else — no re-render, no
// churn.

const SUB_COLLECTION = 'sub'
/** The pull loop's per-channel marks, which carry its gone verdict. Must match
 *  `PULL_COLLECTION` in crates/pin-derive. */
const PULL_COLLECTION = 'pull'

export function useSubscriptionPull() {
  const connected = useAuthStore((s) => s.step === 'connected')
  const appKeyHex = useAuthStore((s) => s.storedKeyHex)

  useEffect(() => {
    if (!connected || !appKeyHex) return
    const key = appKeyHex
    let cancelled = false

    const applyCached = (channelID: string) => {
      const sub = readChannels().find((s) => s.channelID === channelID)
      // A record for a channel we no longer subscribe to: the loop's own cleanup will
      // drop it, and we have no key to read it with anyway.
      if (!sub || cancelled) return
      void applyCachedChannel(sub)
    }

    const applyGone = (channelID: string) => {
      const sub = readChannels().find((s) => s.channelID === channelID)
      if (!sub || cancelled) return
      void applyGoneVerdict(sub)
    }

    // Verdicts first, so a channel judged gone never flashes its cached posts.
    const applyAllCached = async () => {
      if (cancelled) return
      const subs = readChannels()
      await Promise.all(subs.map((sub) => applyGoneVerdict(sub)))
      if (cancelled) return
      for (const sub of subs) {
        void applyCachedChannel(sub)
      }
    }

    let unsubChanges: (() => void) | null = null

    void (async () => {
      // Subscribing needs an OPEN doc, and on desktop that is what waits for the
      // Curator's engine. Subscribing first looked harmless and wasn't: the attach
      // failed against an engine that didn't exist yet, silently and for the whole
      // session, so this loop kept the cache warm while the screen never heard about
      // it — updating only on the next launch, via the mount read below.
      await openDocs(key)
      if (cancelled) return

      // Subscribe BEFORE the read, so a change landing between the two is caught
      // rather than falling into the gap.
      unsubChanges = subscribeDocChanges(({ collection, rkey }) => {
        // NOT filtered to remote changes, unlike the settings overlay. Most `sub/`
        // writes here are LOCAL — this instance's own loop made them — and those are
        // exactly the ones the feed is waiting for. A remote one (a peer device's
        // loop, synced in) is just as welcome.
        if (collection === SUB_COLLECTION) {
          void applyCached(rkey)
          return
        }
        if (collection === PULL_COLLECTION) {
          applyGone(rkey)
          return
        }
        // A stream-level event names no record. It's the signal that content finished
        // downloading, which is precisely when an earlier read may have come up empty,
        // so re-check the set. Bounded by the subscription count.
        if (collection === '') void applyAllCached()
      })

      // Whatever a previous session left cached is current enough to show immediately,
      // rather than waiting out the first pass.
      await applyAllCached()
      // A climb that reaches no key says why, every pass it keeps failing — the desktop log
      // line's counterpart. Silent otherwise, like the rest of the pass report.
      await startPullLoop(key, (report) => {
        try {
          const problems = (JSON.parse(report) as { climbProblems?: string[] })
            .climbProblems
          if (problems?.length)
            console.warn('curator climb:', problems.join('; '))
        } catch {
          // A report that will not parse is a diagnostic lost, nothing more.
        }
      })
    })()

    return () => {
      cancelled = true
      unsubChanges?.()
    }
  }, [connected, appKeyHex])
}
