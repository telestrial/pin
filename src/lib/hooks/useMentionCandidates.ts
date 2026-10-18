import { useCallback, useEffect, useRef, useState } from 'react'
import { directory_collection } from '../../../crates/pin-core/pkg/pin_core.js'
import type { ReachablePerson } from '../../core/network'
import { useAuthStore } from '../../stores/auth'
import { subscribeDocChanges } from '../docs'
import { mentionCandidates } from '../people'

// Everyone the picker can offer, read from the Curator's crawl index (`lib/people`).
//
// Loaded when a picker first opens, then kept current while this box is mounted: read again
// whenever the index or the settings move, so somebody followed a moment ago is offered as
// soon as the Curator has read them, rather than on the next session.

/** How long to let a burst of index writes settle before reading again — the crawl can
 *  write several records in one pass. */
const REFRESH_SETTLE_MS = 500

/** The pool, ranked with `context` — the people this box is most likely to mention — first. */
export function useMentionCandidates(context: readonly string[] = []): {
  candidates: ReachablePerson[]
  loading: boolean
  ensureLoaded: () => void
} {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const [candidates, setCandidates] = useState<ReachablePerson[]>([])
  const [loading, setLoading] = useState(false)
  // Nothing is read until a picker opens; once one has, the pool follows the index.
  const [wanted, setWanted] = useState(false)
  const contextKey = context.join(',')
  const contextRef = useRef(context)
  contextRef.current = context

  const load = useCallback(async () => {
    if (!storedKeyHex) return
    setLoading(true)
    try {
      setCandidates(
        await mentionCandidates(storedKeyHex, [...contextRef.current]),
      )
    } catch (e) {
      // The picker shows what it last had, or nothing; the box still takes text.
      console.warn('mention candidates could not be read:', e)
    } finally {
      setLoading(false)
    }
  }, [storedKeyHex])

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new context is a reason to read again
  useEffect(() => {
    if (wanted) void load()
  }, [wanted, load, contextKey])

  useEffect(() => {
    if (!wanted) return
    let timer: ReturnType<typeof setTimeout> | null = null
    const unsub = subscribeDocChanges(({ collection }) => {
      // A record the crawl wrote, or a follow — the settings record is the one the frontend
      // mirror names `settings` too.
      if (collection !== directory_collection() && collection !== 'settings')
        return
      if (timer) clearTimeout(timer)
      timer = setTimeout(() => void load(), REFRESH_SETTLE_MS)
    })
    return () => {
      if (timer) clearTimeout(timer)
      unsub()
    }
  }, [wanted, load])

  const ensureLoaded = useCallback(() => setWanted(true), [])
  return { candidates, loading, ensureLoaded }
}

// Filter the candidate pool by the text typed after `@`. Empty query shows the
// nearest people (the list is already sorted nearest-first). Matches username or
// handle, case-insensitive substring. Capped so the panel stays small.
export function filterMentionCandidates(
  candidates: readonly ReachablePerson[],
  query: string,
  limit = 8,
): ReachablePerson[] {
  const q = query.trim().toLowerCase()
  const matches = q
    ? candidates.filter(
        (c) =>
          c.username?.toLowerCase().includes(q) ||
          c.handle.toLowerCase().includes(q),
      )
    : candidates
  return matches.slice(0, limit)
}
