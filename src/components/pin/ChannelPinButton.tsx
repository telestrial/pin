import { useState } from 'react'
import type { ChannelManifest } from '../../core/types'
import { formatBytes } from '../../lib/format'
import {
  channelPinByteSize,
  useChannelPinState,
} from '../../lib/hooks/useChannelPinState'
import { pinChannel, unpinChannel } from '../../lib/pins'
import { useAuthStore } from '../../stores/auth'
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
  const connected = useAuthStore((s) => s.step === 'connected')
  // A press waits only for the Curator to accept it, which is the moment it shows.
  const [busy, setBusy] = useState(false)
  const addToast = useToastStore((s) => s.addToast)
  const state = useChannelPinState(manifest, channelID)
  const [confirming, setConfirming] = useState(false)

  if (!connected || !manifest) return null

  const size = channelPinByteSize(manifest)

  // The Curator reads the channel and pins each post not already kept as it reads, so
  // pinning and catching up are one press (`pin_curator::pending`).
  async function handleClick() {
    if (!connected || !manifest || busy) return
    if (state === 'pinned') {
      setConfirming(true)
      return
    }
    setBusy(true)
    try {
      await pinChannel(channelID)
      addToast(
        state === 'edited'
          ? 'Catching the channel up'
          : 'Pinning the channel to your storage',
      )
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Pin failed')
    } finally {
      setBusy(false)
    }
  }

  async function confirmUnpin() {
    setConfirming(false)
    if (!connected) return
    setBusy(true)
    try {
      await unpinChannel(channelID)
      addToast('Unpinning the channel')
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Unpin failed')
    } finally {
      setBusy(false)
    }
  }

  const title =
    state === 'pinned'
      ? `Unpin this channel from your storage (${formatBytes(size)})`
      : state === 'edited'
        ? `Catch up — pin new items (channel is ${formatBytes(size)})`
        : `Pin this channel to your storage (${formatBytes(size)})`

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
          <span className="block size-6">
            <span className="block size-6 border-2 border-neutral-300 border-t-neutral-600 rounded-full animate-spin" />
          </span>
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
