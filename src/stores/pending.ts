import { create } from 'zustand'
import type { PendingCommand } from '../lib/api'

export { postKey } from '../core/feedView'

// The commands this identity has made that the Curator has not finished, as it last
// answered (`usePending`). Never persisted and never written by anything but that reader:
// the Curator's `pending/` records are the only copy, on every device of this identity.

type PendingState = {
  commands: PendingCommand[]
  apply: (commands: PendingCommand[]) => void
}

export const usePendingStore = create<PendingState>((set) => ({
  commands: [],
  apply: (commands) => set({ commands }),
}))
