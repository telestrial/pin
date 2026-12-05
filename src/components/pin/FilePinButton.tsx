import { useState } from 'react'
import type { AttachmentRef } from '../../core/types'
import { call, type PinTarget } from '../../lib/api'
import { formatBytes } from '../../lib/format'
import { pin, targetKey, unpin, useKeptTargets } from '../../lib/pins'
import { useAuthStore } from '../../stores/auth'
import { usePendingStore } from '../../stores/pending'
import { useToastStore } from '../../stores/toast'
import { PinIcon } from './PinIcon'

// Per-file pin affordance on a post attachment tile. Forks on ownership, the
// same way the post-level PinButton does:
//
//   You own the post      → filled green (you host these bytes). Click removes
//                            just this file, as a `remove-file` command to the
//                            Curator. The file-level analog of deleting the post.
//   You don't own the post → mirror this one file into your Library as a
//                            standalone item (a custody relationship separate
//                            from a whole-post pin). Click again to release.
//
// The library pin is named by the post and the file's content hash, which is the file
// wherever its bytes are kept — repack rewrites the URL of the copy, never the hash. A file
// with no content hash has no identity to keep it by, so it offers no pin.
export function FilePinButton({
  attachment,
  channelID,
  publishedAt,
}: {
  attachment: AttachmentRef
  channelID: string
  // The post's publish time. Not for display — it is half of the post's identity, and a
  // library pin needs it to say which post's attachment it is keeping alive.
  publishedAt: string
}) {
  const connected = useAuthStore((s) => s.step === 'connected')
  const ownedChannel = useAuthStore((s) =>
    s.myChannels.find((c) => c.channelID === channelID),
  )
  const addToast = useToastStore((s) => s.addToast)
  const target: PinTarget | null = attachment.contentHash
    ? { channelID, publishedAt, file: attachment.contentHash }
    : null
  const isPinned = useKeptTargets().has(target ? targetKey(target) : '')

  const [pressing, setPressing] = useState(false)
  const isOwned = !!ownedChannel
  const busy = pressing

  const retractFile = async () => {
    if (!ownedChannel) return
    const ok = window.confirm(
      'Remove this file from the post? People who pinned it keep their copies.',
    )
    if (!ok) return
    setPressing(true)
    try {
      // The Curator accepts it at once and finishes it in the background: the file out of
      // the post, your endorsements on it withdrawn, its bytes freed when nothing else of
      // yours holds them (`pin_curator::pending`).
      const id = crypto.randomUUID()
      const command = {
        verb: 'remove-file',
        channelID: ownedChannel.channelID,
        publishedAt,
        url: attachment.url,
      } as const
      const answer = await call(command, id)
      if (answer.error) throw new Error(answer.error.message)
      // Gone from your screens on the press, ahead of the read that will say the same.
      const pending = usePendingStore.getState()
      if (!pending.commands.some((c) => c.id === id)) {
        pending.apply([
          ...pending.commands,
          { ...command, id, at: new Date().toISOString() },
        ])
      }
      addToast('Removing the file from the post')
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Remove failed')
    } finally {
      setPressing(false)
    }
  }

  const toggleLibraryPin = async () => {
    if (!connected || !target) return
    setPressing(true)
    try {
      if (isPinned) {
        await unpin(target)
        addToast('File removed from your library')
      } else {
        await pin(target)
        addToast('File pinned to your library')
      }
    } catch (err) {
      addToast(err instanceof Error ? err.message : 'Pin failed')
    } finally {
      setPressing(false)
    }
  }

  const handleClick = (e: React.MouseEvent) => {
    e.stopPropagation()
    if (!connected || busy) return
    if (isOwned) {
      void retractFile()
    } else {
      void toggleLibraryPin()
    }
  }

  const size = formatBytes(attachment.byteSize)
  const title = isOwned
    ? `Remove this file from the post (${size})`
    : isPinned
      ? `Remove this file from your library (${size})`
      : `Pin this file to your library (${size})`

  // Attachment pins are invisible at rest and minimal: the whole pill — bg,
  // shadow, icon — appears (quickly) only when the cursor is essentially on the
  // button itself (opacity-0 + hover:opacity-100; an opacity-0 element still
  // captures pointer events), and disappears just as fast when you leave.
  // Once visible, the color follows the same ownership axis as the post
  // PinButton: green = "you own it", light green = "click to own it".
  //  owned / library-pinned → owned green; brightens within the owned family on
  //                           direct hover (click retracts the file / releases
  //                           the library pin)
  //  pinnable               → light green; brightens on hover (click mirrors the
  //                           file to your library)
  const stateAndClass =
    isOwned || isPinned
      ? ({
          state: 'pinned',
          cls: 'text-green-700 hover:text-green-600',
        } as const)
      : ({
          state: 'pinnable',
          cls: 'text-green-400 hover:text-green-500',
        } as const)

  // Nothing to keep it by.
  if (!isOwned && !target) return null

  return (
    <button
      type="button"
      onClick={handleClick}
      disabled={busy || !connected}
      title={title}
      aria-label={title}
      aria-pressed={!isOwned && isPinned}
      className={`absolute top-1.5 right-1.5 p-1 rounded-full bg-white/80 backdrop-blur-sm shadow-sm cursor-pointer opacity-0 hover:opacity-100 focus:opacity-100 transition-all duration-150 disabled:cursor-default disabled:opacity-50 ${stateAndClass.cls}`}
    >
      {busy ? (
        <span className="block size-6">
          <span className="block size-6 border-2 border-neutral-300 border-t-neutral-600 rounded-full animate-spin" />
        </span>
      ) : (
        <PinIcon state={stateAndClass.state} aria-hidden="true" />
      )}
    </button>
  )
}
