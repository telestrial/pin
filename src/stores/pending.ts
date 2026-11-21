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

/** What a publish says while the device holding its files is not the one reading.
 *  Mirrors `pin_curator::pending::WAITING_ON_DEVICE`. */
export const WAITING_ON_DEVICE = 'waiting on the device that holds its files'

export const usePendingStore = create<PendingState>((set) => ({
  commands: [],
  apply: (commands) => set({ commands }),
}))
