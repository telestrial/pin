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
  // The doc's durable Sia snapshot (`pin_curator::snapshot`): off | pushed | error,
  // projected out of its publish state by `useSnapshotPointer` on both platforms.
  mirrorState: string
  mirrorUrl: string | null
  mirrorError: string | null
  lastError: string | null
  // Whether this instance's doc holds what this identity has published, as the Curator's
  // restore reports it (`pin_curator::restore`, read by `useDocRestore`).
  //
  // On web the doc is a fresh MemStore every session, so until it is put back it says this
  // identity endorses nothing, comments nothing and follows nobody; screens that would show
  // that as empty wait on 'ready'. 'unknown' is a snapshot that exists and could not be
  // reached, which the Curator retries; 'ready' covers both a restored doc and an identity
  // that has published no snapshot at all. 'outdated' is a snapshot in a format this
  // version does not read, which puts up the screen offering a reset. The Curator holds its
  // own publishing loops on the same answer.
  docRestore: 'pending' | 'ready' | 'unknown' | 'outdated'
  // Whether the REST of the snapshot is back too: the index chunks beyond the first object.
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
