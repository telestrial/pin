import type { PinState } from '../../components/pin/PinIcon'
import { useAuthStore } from '../../stores/auth'
import { usePendingStore } from '../../stores/pending'
import { type PinInput, usePinStore } from '../../stores/pin'
import type { HeldPin, PendingCommand } from '../api'
import { pinPresses, pressOf, targetKey } from '../pins'

// Drift-aware pin state for something a screen shows.
//
// Identity: the pin's target — a post by `(channelID, publishedAt)`, which an edit
// preserves so the logical post keeps its timestamp; a file by its content hash; a comment
// by its own address. Comparison: if the kept copy's contentHash differs from what is shown,
// the thing drifted under you → 'edited'. Otherwise → 'pinned'. Not kept → 'pinnable'.
// Without a contentHash on either side there is no drift to see: plain custody.
//
// A press shows at once: a pin pending reads as kept and current, an unpin pending as let go.
//
// Surface scope: the library views (MyStorage tiles, PinSidebar rows) show items as plain
// 'pinned'; drift surfaces where channel state and your custody are side by side.

// Pure form of usePinState, exposed for testing.
export function computePinState(
  input: PinInput,
  myChannels: readonly { channelID: string }[],
  pinned: readonly HeldPin[],
  pending: readonly PendingCommand[],
): PinState {
  // Owned posts are always 'pinned' — the manifest is yours, the bytes are in your Sia
  // scope, and editing makes the new version, so there is no older copy of yours to drift
  // from.
  if (myChannels.some((c) => c.channelID === input.channel.channelID))
    return 'pinned'

  const press = pressOf(pinPresses(pending), input.target)
  if (press !== undefined) return press ? 'pinned' : 'pinnable'
  const key = targetKey(input.target)
  const pin = pinned.find((p) => targetKey(p.target) === key)
  if (!pin) return 'pinnable'
  if (
    pin.item.contentHash &&
    input.item.contentHash &&
    pin.item.contentHash !== input.item.contentHash
  ) {
    return 'edited'
  }
  return 'pinned'
}

export function usePinState(input: PinInput): PinState {
  const myChannels = useAuthStore((s) => s.myChannels)
  const pinned = usePinStore((s) => s.pinned)
  const pending = usePendingStore((s) => s.commands)
  return computePinState(input, myChannels, pinned, pending)
}
