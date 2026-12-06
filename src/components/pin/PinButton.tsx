import { useState } from 'react'
import { formatBytes } from '../../lib/format'
import { itemPinByteSize } from '../../lib/hooks/useChannelPinState'
import { usePinState } from '../../lib/hooks/usePinState'
import { pin, unpin } from '../../lib/pins'
import { confirmAndDeletePost } from '../../lib/posts'
import { useAuthStore } from '../../stores/auth'
import type { PinInput } from '../../stores/pin'
import { useToastStore } from '../../stores/toast'
import { PinIcon } from './PinIcon'

export function PinButton({ input }: { input: PinInput }) {
  const connected = useAuthStore((s) => s.step === 'connected')
  const myChannels = useAuthStore((s) => s.myChannels)
  const addToast = useToastStore((s) => s.addToast)
  const pinState = usePinState(input)

  // A press waits only for the Curator to accept it, which is the moment it shows.
  const [pressing, setPressing] = useState(false)

  const ownedChannel = myChannels.find(
    (c) => c.channelID === input.channel.channelID,
  )
  const isOwned = !!ownedChannel
  const busy = pressing

  const handleClick = async (e: React.MouseEvent) => {
    e.stopPropagation()
    if (!connected || busy) return

    if (isOwned && ownedChannel) {
      setPressing(true)
      try {
        await confirmAndDeletePost(
          ownedChannel.channelID,
          input.item.publishedAt,
        )
      } finally {
        setPressing(false)
      }
      return
    }

    // The Curator keeps it, or lets it go, in the background (`pin_curator::pending`); the
    // press shows at once.
    setPressing(true)
    try {
      if (pinState === 'pinned') {
        await unpin(input.target)
        addToast('Unpinned')
      } else {
        await pin(input.target)
        addToast(
          pinState === 'edited'
            ? 'Updating your pinned copy'
            : 'Pinned to your storage',
        )
      }
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Pin failed')
    } finally {
      setPressing(false)
    }
  }

  // Content-byte size of what this pin mirrors (body + attachments) —
  // the same number the sidebar storage bar moves by, surfaced on hover.
  const size = formatBytes(itemPinByteSize(input.item))
  const title = isOwned
    ? 'Retract from your channel and storage'
    : pinState === 'edited'
      ? `Update your pinned copy to the current version (${size})`
      : pinState === 'pinned'
        ? `Unpin from your storage (${size})`
        : `Pin to your storage (${size})`

  // Color axis is ownership: green = "you own it", light green = "click to own
  // it". (State-aware PinIcon uses currentColor, so the parent button drives
  // color + opacity.)
  //  pinnable / edited → light green, never dimmed; brightens slightly on hover
  //                      (the offer to own). edited keeps its drift dot.
  //  pinned            → owned green, dimmed at rest; hovering lifts the dim and
  //                      brightens within the owned-green family ("wakes up as
  //                      you reach for it"), fading back out as you move away.
  const colorClass =
    pinState === 'pinned'
      ? 'text-green-700 opacity-50 hover:opacity-100 hover:text-green-600'
      : 'text-green-400 hover:text-green-500'

  return (
    <button
      type="button"
      onClick={handleClick}
      disabled={busy || !connected}
      title={title}
      aria-pressed={pinState === 'pinned'}
      className={`p-1 cursor-pointer transition-all duration-300 disabled:cursor-default disabled:opacity-50 ${colorClass}`}
    >
      {busy ? (
        <span className="block size-6">
          <span className="block size-6 border-2 border-neutral-300 border-t-neutral-600 rounded-full animate-spin" />
        </span>
      ) : (
        <PinIcon state={pinState} aria-hidden="true" />
      )}
    </button>
  )
}
