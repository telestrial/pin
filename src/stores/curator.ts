import { create } from 'zustand'

// The web instance's curation status — the fields only the running hooks know.
//
// On desktop these come off the native Curator's IPC status struct. On web there's
// no process to ask, so the hooks that do the work report into here and
// `curatorStatus()` assembles the same shape out of it. Same interface either way;
// this store is just where the web half's answers live.
//
// Purely runtime (nothing persisted) — it's live status, not durable state, exactly
// like stores/sync.ts.

type CuratorState = {
  // When this instance's doc engine came up (for uptime). Null = not open.
  openedAt: number | null
  // The iroh-docs replica namespace this instance opened.
  namespace: string | null
  // Result of publishing the did:dht document ("ok …" / "failed: …").
  didDhtPublished: string | null
  // The doc's durable Sia snapshot (lib/docsMirror.ts): off | pushed | error.
  // Lives here on BOTH platforms — the snapshot is TS, running over whichever doc
  // engine is present, so `curatorStatus()` overlays these onto the native status
  // too rather than the Rust process reporting a mirror it doesn't run.
  mirrorState: string
  mirrorUrl: string | null
  mirrorError: string | null
  lastError: string | null
  // Whether this instance's doc holds what this identity has published.
  //
  // 'pending' until a boot establishes it, and on web that takes a read: the doc is a
  // fresh MemStore every session, so a doc nobody restored says this identity endorses
  // nothing, comments nothing and follows nobody. Loops that publish current state read
  // this before saying so on the network. 'unknown' is a snapshot that exists and could
  // not be reached, which retries; 'ready' covers both a restored doc and an identity
  // that has published no snapshot at all. 'outdated' is a snapshot in a format this
  // version does not read: no retry will read it, so nothing retries, and the loops stay
  // held until the account is reset.
  docRestore: 'pending' | 'ready' | 'unknown' | 'outdated'
  // Whether the REST of the snapshot is back too: the index chunks beyond the first
  // object. Core arrives with the first object and is what `docRestore` reports; the
  // snapshot loop waits on this one as well, because a mirror taken before the chunks are
  // back would publish a doc missing them over the copy that has them.
  indexRestore: 'pending' | 'ready' | 'unknown'
  set: (p: Partial<Omit<CuratorState, 'set' | 'reset'>>) => void
  reset: () => void
}

const INITIAL = {
  openedAt: null,
  namespace: null,
  didDhtPublished: null,
  mirrorState: 'off',
  mirrorUrl: null,
  mirrorError: null,
  lastError: null,
  docRestore: 'pending' as const,
  indexRestore: 'pending' as const,
}

export const useCuratorStore = create<CuratorState>()((set) => ({
  ...INITIAL,
  set: (p) => set(p),
  reset: () => set(INITIAL),
}))
