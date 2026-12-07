import { create } from 'zustand'
import type { PendingCommand } from '../lib/api'

export { postKey } from '../core/feedView'

// The commands this identity has made that the Curator has not finished, as it last
// answered (`usePending`). Never persisted and never written by anything but that reader:
// the Curator's `pending/` records are the only copy, on every device of this identity.

type PendingState = {
  commands: PendingCommand[]
  /** Show `commands` now: a press laying its own command over the list ahead of the
   *  Curator's next answer. */
  apply: (commands: PendingCommand[]) => void
  /** A ticket for a read of the Curator's list, taken as the read starts. */
  begin: () => number
  /** Show what the read holding `ticket` answered, unless something newer is already
   *  shown: a read answered after another that started later, or a press made after it
   *  started. Answers whether it was shown. Reads run concurrently and land in any
   *  order, so without this an older answer could put a finished command back on screen. */
  applyRead: (ticket: number, commands: PendingCommand[]) => boolean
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

// One counter orders reads and presses: a read's ticket is taken when it starts, a press
// takes one when it is shown, and `shownAt` is the ticket of whatever is on screen.
let counter = 0
let shownAt = 0

export const usePendingStore = create<PendingState>((set) => ({
  commands: [],
  apply: (commands) => {
    shownAt = ++counter
    set({ commands })
  },
  begin: () => ++counter,
  applyRead: (ticket, commands) => {
    if (ticket < shownAt) return false
    shownAt = ticket
    set({ commands })
    return true
  },
}))
