import { create } from 'zustand'
import type { AccountSnapshot } from '../core/pin'

import type { ItemRef } from '../core/types'
import { type HeldPin, type PinTarget, read } from '../lib/api'

// What this identity keeps, as the Curator last answered (`usePins`), and the storage meter.
//
// The Curator writes every pin record — `pin` and `unpin` are its commands — and this is
// only its answer to the `pins` read, so it is never persisted and nothing here writes it
// but that reader. What a press has asked for and the Curator has not finished is in the
// pending store; `lib/pins` lays the two over each other for a screen.

/** One pin, as the doc holds it. Mirrors `pin_curator::pins::PinnedRecord` field for field. */
export type PinnedItemRef = {
  item: ItemRef
  channel: {
    authorHandle: string
    channelID: string
    name: string
  }
  objectID: string
  /** The objects holding the item's attachments in this identity's scope. */
  attachmentObjectIDs: string[]
  /** What a library pin is a copy of, when it is one: a post's file, a comment under the
   *  post, or one of the comment's files. Mirrors `pin_curator::pins::PinOrigin`. */
  origin?: {
    channelID: string
    publishedAt: string
    commentActor?: string
    commentCreatedAt?: string
    commentFileHash?: string
  }
  pinnedAt: string
}

/** What a pin button shows and presses: the item as the screen has it, the channel it is
 *  in, and the target a `pin` command names it by. */
export type PinInput = {
  item: ItemRef
  channel: PinnedItemRef['channel']
  target: PinTarget
}

// At-most-one-in-flight account refresh. Coalesces bursts into at most one follow-up
// read after the current one settles — each read walks the account's object history.
let accountRefreshInFlight: Promise<void> | null = null
let accountRefreshPending = false

type PinState = {
  /** What the Curator holds, oldest pinned first. */
  pinned: HeldPin[]
  account: AccountSnapshot | null
  applyPins: (pinned: HeldPin[]) => void
  /** Read the meter from the Curator again. A read that fails keeps the last reading. */
  refreshAccount: () => Promise<void>
  reset: () => void
}

export const usePinStore = create<PinState>()((set, get) => ({
  pinned: [],
  account: null,
  applyPins: (pinned) => set({ pinned }),
  refreshAccount: async () => {
    if (accountRefreshInFlight) {
      accountRefreshPending = true
      return accountRefreshInFlight
    }
    accountRefreshInFlight = (async () => {
      try {
        const answer = await read({ read: 'account' })
        if (answer.ok) set({ account: answer.ok })
        else console.warn('account: could not read:', answer.error.message)
      } catch (e) {
        console.warn('account: could not read:', e)
      } finally {
        accountRefreshInFlight = null
        const again = accountRefreshPending
        accountRefreshPending = false
        if (again) get().refreshAccount()
      }
    })()
    return accountRefreshInFlight
  },
  reset: () => set({ pinned: [], account: null }),
}))
