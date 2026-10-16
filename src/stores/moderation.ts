// Who this identity has muted and blocked, as last read from the Curator. One copy for the
// whole app, kept current by `useModerationSync`, so that a feed row asking costs nothing.

import { create } from 'zustand'
import type { Moderation } from '../core/moderation'

type ModerationState = {
  /** Null until first read: nothing is hidden on a guess. */
  moderation: Moderation | null
  setModeration: (moderation: Moderation | null) => void
}

export const useModerationStore = create<ModerationState>()((set) => ({
  moderation: null,
  setModeration: (moderation) => set({ moderation }),
}))
