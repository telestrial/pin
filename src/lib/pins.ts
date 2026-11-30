import { useMemo } from 'react'
import { usePendingStore } from '../stores/pending'
import { usePinStore } from '../stores/pin'
import { call, type HeldPin, type PendingCommand, type PinTarget } from './api'

// Pinning, from the client side: two commands to the Curator, and what a screen shows while
// they are pending.
//
// A press is the person's own act, so it shows on the press (see CLAUDE.md, "your own acts
// are always instant for you"): a pin pending reads as kept and an unpin pending as let go,
// ahead of the `pins` read that will say the same. Each target's latest press is what it
// shows, as it is what the Curator ends with — a later pin or unpin of the same thing waits
// for the one before it.

/** One key per target, for sets and lookups. */
export function targetKey(t: PinTarget): string {
  return [
    t.channelID,
    t.publishedAt,
    t.comment?.actor ?? '',
    t.comment?.createdAt ?? '',
    t.file ?? '',
  ].join('\u0000')
}

/** A post, as a pin target. */
export function postTarget(channelID: string, publishedAt: string): PinTarget {
  return { channelID, publishedAt }
}

type PinCommand = Extract<PendingCommand, { verb: 'pin' | 'unpin' }>

function isPinCommand(c: PendingCommand): c is PinCommand {
  return c.verb === 'pin' || c.verb === 'unpin'
}

/** What each target's latest pending press asks: `true` to keep it, `false` to let it go. A
 *  cancelled pin asks nothing. */
export function pendingPresses(
  pending: readonly PendingCommand[],
): Map<string, boolean> {
  const presses = pending
    .filter(isPinCommand)
    .filter((c) => !(c.verb === 'pin' && c.cancelled))
    .sort((a, b) => a.at.localeCompare(b.at) || a.id.localeCompare(b.id))
  const out = new Map<string, boolean>()
  for (const c of presses) out.set(targetKey(c.target), c.verb === 'pin')
  return out
}

/** The targets this identity keeps as a screen should show them: what is held, as the
 *  latest pending press of each leaves it. */
export function keptTargets(
  pinned: readonly HeldPin[],
  pending: readonly PendingCommand[],
): Set<string> {
  const kept = new Set(pinned.map((p) => targetKey(p.target)))
  for (const [key, keep] of pendingPresses(pending)) {
    if (keep) kept.add(key)
    else kept.delete(key)
  }
  return kept
}

/** `keptTargets`, from the stores. */
export function useKeptTargets(): Set<string> {
  const pinned = usePinStore((s) => s.pinned)
  const pending = usePendingStore((s) => s.commands)
  return useMemo(() => keptTargets(pinned, pending), [pinned, pending])
}

/** The held pins as a screen should show them: an unpin pending takes one off at once. */
export function useShownPins(): HeldPin[] {
  const pinned = usePinStore((s) => s.pinned)
  const pending = usePendingStore((s) => s.commands)
  return useMemo(() => {
    const presses = pendingPresses(pending)
    return pinned.filter((p) => presses.get(targetKey(p.target)) !== false)
  }, [pinned, pending])
}

/** Ask the Curator to keep `target`, or to let it go, and show the press at once. */
async function press(verb: 'pin' | 'unpin', target: PinTarget): Promise<void> {
  const id = crypto.randomUUID()
  const answer = await call({ verb, target }, id)
  if (answer.error) throw new Error(answer.error.message)
  const pending = usePendingStore.getState()
  if (pending.commands.some((c) => c.id === id)) return
  const at = new Date().toISOString()
  const command: PendingCommand =
    verb === 'pin'
      ? { verb, target, pinnedAt: at, id, at }
      : { verb, target, id, at }
  pending.apply([...pending.commands, command])
}

/** Keep `target`. */
export function pin(target: PinTarget): Promise<void> {
  return press('pin', target)
}

/** Stop keeping `target`. */
export function unpin(target: PinTarget): Promise<void> {
  return press('unpin', target)
}
