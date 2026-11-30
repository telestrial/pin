import { useState } from 'react'
import type { ChannelManifest } from '../../core/types'
import type { PinTarget } from '../../lib/api'
import { formatBytes } from '../../lib/format'
import {
  channelPinByteSize,
  computeChannelPinState,
  useChannelPinState,
} from '../../lib/hooks/useChannelPinState'
import {
  pendingPresses,
  pin,
  postTarget,
  targetKey,
  unpin,
} from '../../lib/pins'
import { useAuthStore } from '../../stores/auth'
import { usePendingStore } from '../../stores/pending'
import { usePinStore } from '../../stores/pin'
import { useToastStore } from '../../stores/toast'
import { Modal } from '../ui/Modal'
import { PinIcon } from './PinIcon'

// Channel-level pin for a channel you DON'T own (owned channels use the
// retract path instead). Same icon, same green as the item PinButton; the
// click forks on the channel-pin state:
//   pinnable → pin all current items (body + attachments)
//   edited   → catch up: pin the new/drifted items (same fan-out, dedup'd)
//   pinned   → unpin all (behind a confirm — the one bulk-release mis-click)
// The hover tooltip shows the channel's content size — the same number the
// sidebar storage bar moves by, since both speak in content bytes.
export function ChannelPinButton({
  manifest,
  channelID,
  channelName,
}: {
  manifest: ChannelManifest | undefined
  authorHandle: string
  channelID: string
  channelName: string
}) {
  const client = useAuthStore((s) => s.client)
  // Presses being sent, one per post: each is accepted by the Curator and finished in the
  // background, so this lasts only as long as the asking.
  const [job, setJob] = useState<{
    done: number
    total: number
    mode: 'pin' | 'unpin'
  } | null>(null)
  const busy = !!job
  const addToast = useToastStore((s) => s.addToast)
  const state = useChannelPinState(manifest, channelID)
  const [confirming, setConfirming] = useState(false)

  if (!client || !manifest) return null

  const size = channelPinByteSize(manifest)

  /** Send one press per target, counting as they are accepted. */
  async function pressAll(
    mode: 'pin' | 'unpin',
    targets: PinTarget[],
  ): Promise<{ total: number; failed: number }> {
    setJob({ done: 0, total: targets.length, mode })
    let failed = 0
    try {
      for (const target of targets) {
        try {
          await (mode === 'pin' ? pin(target) : unpin(target))
        } catch {
          failed++
        }
        setJob((j) => (j ? { ...j, done: j.done + 1 } : j))
      }
    } finally {
      setJob(null)
    }
    return { total: targets.length, failed }
  }

  async function handleClick() {
    if (!client || !manifest || busy) return
    if (state === 'pinned') {
      setConfirming(true)
      return
    }
    // Every post not already kept as it reads: a pin of a post brings an older copy up to
    // date, so catching up and pinning are the same press.
    const { pinned } = usePinStore.getState()
    const { commands } = usePendingStore.getState()
    const targets = manifest.items
      .filter(
        (item) =>
          computeChannelPinState([item], channelID, pinned, commands) !==
          'pinned',
      )
      .map((item) => postTarget(channelID, item.publishedAt))
    const { total, failed } = await pressAll('pin', targets)
    if (failed === 0) {
      addToast(
        state === 'edited'
          ? 'Catching the channel up'
          : 'Pinning the channel to your storage',
      )
    } else {
      addToast(`Pinning ${total - failed} of ${total} — ${failed} failed`)
    }
  }

  async function confirmUnpin() {
    setConfirming(false)
    if (!client) return
    const { commands } = usePendingStore.getState()
    const presses = pendingPresses(commands)
    const targets = usePinStore
      .getState()
      .pinned.filter(
        (p) =>
          p.channel.channelID === channelID &&
          presses.get(targetKey(p.target)) !== false,
      )
      .map((p) => p.target)
    const { total, failed } = await pressAll('unpin', targets)
    addToast(
      failed === 0
        ? 'Unpinning the channel'
        : `Unpinning ${total - failed} of ${total} — ${failed} failed`,
    )
  }

  const title = job
    ? `${job.mode === 'unpin' ? 'Unpinning' : 'Pinning'} ${job.done}/${job.total}…`
    : state === 'pinned'
      ? `Unpin this channel from your storage (${formatBytes(size)})`
      : state === 'edited'
        ? `Catch up — pin new items (channel is ${formatBytes(size)})`
        : `Pin this channel to your storage (${formatBytes(size)})`

  // Fill direction: pinning fills the pin bottom-up (done/total), unpinning
  // drains it back down (remaining/total).
  const pct =
    job && job.total > 0
      ? job.mode === 'unpin'
        ? ((job.total - job.done) / job.total) * 100
        : (job.done / job.total) * 100
      : 0

  // Color axis matches the item PinButton: green = "you own it", light green
  // = "click to own it". (PinIcon uses currentColor; the button drives color +
  // opacity.)
  //  pinnable / edited → light green, never dimmed (the offer to own the channel)
  //  pinned            → owned green, dimmed at rest; hover lifts the dim and
  //                      brightens within the owned-green family, fading back out
  const colorClass =
    state === 'pinned'
      ? 'text-green-700 opacity-50 hover:opacity-100 hover:text-green-600'
      : 'text-green-400 hover:text-green-500'

  return (
    <>
      <button
        type="button"
        onClick={handleClick}
        disabled={busy}
        title={title}
        aria-pressed={state === 'pinned'}
        className={`p-1 cursor-pointer transition-all duration-300 disabled:cursor-default disabled:opacity-50 ${colorClass}`}
      >
        {busy ? (
          <ProgressPin pct={pct} />
        ) : (
          <PinIcon state={state} aria-hidden="true" />
        )}
      </button>
      {confirming && (
        <Modal
          onClose={() => setConfirming(false)}
          labelledBy="unpin-channel-title"
          describedBy="unpin-channel-desc"
        >
          <h2
            id="unpin-channel-title"
            className="text-base font-semibold text-neutral-900"
          >
            Unpin this channel?
          </h2>
          <p id="unpin-channel-desc" className="mt-2 text-sm text-neutral-600">
            This releases all {manifest.items.length} post
            {manifest.items.length === 1 ? '' : 's'} you've pinned from “
            {channelName}” from your storage ({formatBytes(size)}). You can pin
            it again anytime.
          </p>
          <div className="mt-4 flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setConfirming(false)}
              className="px-3 py-1.5 text-xs font-medium text-neutral-700 hover:text-neutral-900 bg-neutral-100 hover:bg-neutral-200 rounded-md transition-colors cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={confirmUnpin}
              className="px-3 py-1.5 text-xs font-medium text-white bg-red-600 hover:bg-red-700 rounded-md transition-colors cursor-pointer"
            >
              Unpin all
            </button>
          </div>
        </Modal>
      )}
    </>
  )
}

// The pin glyph as a determinate progress indicator: a neutral outline with
// a green fill rising from the bottom as `pct` climbs (0→100). The fill is a
// bottom-anchored, height-clipped copy of the solid pin layered over the
// outline, so the pin shape itself "fills with green" in place. Pinning
// fills up; unpinning drains down (caller flips pct accordingly).
function ProgressPin({ pct }: { pct: number }) {
  const h = Math.max(0, Math.min(100, pct))
  return (
    <span className="relative inline-flex size-6 text-neutral-400">
      <PinIcon state="pinnable" aria-hidden="true" />
      <span
        className="absolute inset-x-0 bottom-0 overflow-hidden text-green-600 transition-[height] duration-200"
        style={{ height: `${h}%` }}
      >
        <span className="absolute bottom-0 left-0 inline-flex size-6">
          <PinIcon state="pinned" aria-hidden="true" />
        </span>
      </span>
    </span>
  )
}
