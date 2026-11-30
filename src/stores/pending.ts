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

/** What a channel edit says while an earlier edit of the same channel is pending.
 *  Mirrors `pin_curator::pending::WAITING_ON_EARLIER_EDIT`. */
export const WAITING_ON_EARLIER_EDIT =
  'waiting on an earlier edit of this channel'

/** What a pin or unpin says while an earlier one of the same thing is pending. Mirrors
 *  `pin_curator::pending::WAITING_ON_EARLIER_PIN`. */
export const WAITING_ON_EARLIER_PIN =
  'waiting on an earlier pin or unpin of the same thing'

export const usePendingStore = create<PendingState>((set) => ({
  commands: [],
  apply: (commands) => set({ commands }),
}))
