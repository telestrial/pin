import { useMemo } from 'react'
import { usePendingStore } from '../stores/pending'
import { usePinStore } from '../stores/pin'
import { call, type HeldPin, type PendingCommand, type PinTarget } from './api'

// Pinning, from the client side: commands to the Curator, and what a screen shows while they
// are pending.
//
// A press is the person's own act, so it shows on the press (see CLAUDE.md, "your own acts
// are always instant for you"): a pin pending reads as kept and an unpin pending as let go,
// ahead of the `pins` read that will say the same. A channel's pin or unpin presses every
// post of it the same way. Whatever was pressed last is what shows, as it is what the
// Curator ends with — a later press of the same thing waits for the one before it.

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

/** Whether a target is a post itself, which a channel's pin or unpin covers — not one of its
 *  files or comments, which are kept on their own. */
function isPost(t: PinTarget): boolean {
  return !t.comment && !t.file
}

/** One pending press: keep or let go, and when, to tell which came last. */
type Press = { keep: boolean; at: string; id: string }

function later(a: Press | undefined, b: Press | undefined): Press | undefined {
  if (!a) return b
  if (!b) return a
  const order = a.at.localeCompare(b.at) || a.id.localeCompare(b.id)
  return order > 0 ? a : b
}

/** The latest pending press of each target, and of each channel. A cancelled pin asks
 *  nothing. */
export type Presses = {
  targets: Map<string, Press>
  channels: Map<string, Press>
}

export function pinPresses(pending: readonly PendingCommand[]): Presses {
  const targets = new Map<string, Press>()
  const channels = new Map<string, Press>()
  for (const c of pending) {
    if (c.verb === 'pin' || c.verb === 'unpin') {
      if (c.verb === 'pin' && c.cancelled) continue
      const key = targetKey(c.target)
      const p = { keep: c.verb === 'pin', at: c.at, id: c.id }
      targets.set(key, later(targets.get(key), p) as Press)
    } else if (c.verb === 'pin-channel' || c.verb === 'unpin-channel') {
      const p = { keep: c.verb === 'pin-channel', at: c.at, id: c.id }
      channels.set(c.channelID, later(channels.get(c.channelID), p) as Press)
    }
  }
  return { targets, channels }
}

/** What the latest pending press of `target` asks — `true` keep, `false` let go — counting a
 *  press of its whole channel for a post. Nothing pending is `undefined`. */
export function pressOf(
  presses: Presses,
  target: PinTarget,
): boolean | undefined {
  const own = presses.targets.get(targetKey(target))
  const channel = isPost(target)
    ? presses.channels.get(target.channelID)
    : undefined
  return later(own, channel)?.keep
}

/** The targets this identity keeps as a screen should show them: what is held, as the
 *  latest pending press of each leaves it. Only targets pressed or held are in it — a post a
 *  channel pin is about to pin is asked of `pressOf`. */
export function keptTargets(
  pinned: readonly HeldPin[],
  pending: readonly PendingCommand[],
): Set<string> {
  const presses = pinPresses(pending)
  const kept = new Set<string>()
  for (const p of pinned)
    if (pressOf(presses, p.target) !== false) kept.add(targetKey(p.target))
  for (const [key, press] of presses.targets) if (press.keep) kept.add(key)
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
    const presses = pinPresses(pending)
    return pinned.filter((p) => pressOf(presses, p.target) !== false)
  }, [pinned, pending])
}

/** Send a command and show it at once as pending. */
async function press(command: PendingCommandInput): Promise<void> {
  const id = crypto.randomUUID()
  const answer = await call(command, id)
  if (answer.error) throw new Error(answer.error.message)
  const pending = usePendingStore.getState()
  if (pending.commands.some((c) => c.id === id)) return
  const at = new Date().toISOString()
  const shown: PendingCommand =
    command.verb === 'pin'
      ? { ...command, pinnedAt: at, id, at }
      : { ...command, id, at }
  pending.apply([...pending.commands, shown])
}

type PendingCommandInput =
  | { verb: 'pin'; target: PinTarget }
  | { verb: 'unpin'; target: PinTarget }
  | { verb: 'pin-channel'; channelID: string }
  | { verb: 'unpin-channel'; channelID: string }

/** Keep `target`. */
export function pin(target: PinTarget): Promise<void> {
  return press({ verb: 'pin', target })
}

/** Stop keeping `target`. */
export function unpin(target: PinTarget): Promise<void> {
  return press({ verb: 'unpin', target })
}

/** Keep every post of somebody else's channel as it reads now. */
export function pinChannel(channelID: string): Promise<void> {
  return press({ verb: 'pin-channel', channelID })
}

/** Stop keeping every post of a channel. */
export function unpinChannel(channelID: string): Promise<void> {
  return press({ verb: 'unpin-channel', channelID })
}
