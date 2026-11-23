import { Check, Recycle } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { portalKey } from '../../core/feed'
import { call, type PendingCommand } from '../../lib/api'
import { usePendingReposts } from '../../lib/hooks/usePending'
import type { PortalTarget } from '../../lib/repost'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'
import { usePendingStore } from '../../stores/pending'
import { useToastStore } from '../../stores/toast'
import { ChannelAvatar } from '../channel/ChannelAvatar'

// Circulating somebody else's post in one of your own channels.
//
// A multi-select rather than a single act, because a Pin identity speaks as several
// channels and "which voice is circulating this" is a real question with more than one
// answer. Closest thing anywhere else is Tumblr's reblog-to-which-blog picker — except
// this makes a REFERENCE where Tumblr makes a copy, so the post stays the author's and
// stays revocable by them.
//
// Each checkmark is a command to the Curator (`repost` / `unrepost`), which commits the
// channel and keeps this identity's repost endorsement standing while any of its channels
// carries the post. The check moves on the press — the pending command is what it shows
// until the channel's record says the same — and a failing one is in the sidebar's In flight.

/** The channels this identity could circulate a post through, and which already do. */
function useOwnChannels(target: PortalTarget | null) {
  const myChannels = useAuthStore((s) => s.myChannels)
  const manifests = useFeedStore((s) => s.manifests)
  const pending = usePendingReposts()

  const key = target ? portalKey(target) : ''
  return myChannels
    .filter((c) => c.channelID !== target?.channelID)
    .map((c) => {
      const manifest = manifests[c.channelID]
      return {
        channelID: c.channelID,
        channelKey: c.channelKey,
        name: manifest?.name ?? c.name,
        avatar: manifest?.avatar,
        // A pending press says what will be true; otherwise the manifest says what is.
        // Absent manifest reads as "not carrying it", which is the safe direction: the
        // worst case is a channel that already has it offering to add it again, and a
        // repost of what is carried commits nothing.
        carries:
          pending.get(c.channelID)?.get(key) ??
          (manifest?.reposts ?? []).some((r) => portalKey(r) === key),
      }
    })
}

export function RepostButton({
  target,
  sourceName,
  contentHash,
  count,
}: {
  /** The post to circulate, or null when it cannot be — see `repostTargetFor`. */
  target: PortalTarget | null
  /** The source channel's name, cached on the portal so a row renders before it
   *  resolves. */
  sourceName?: string
  /** The version circulated, for the repost endorsement's `version` field. */
  contentHash?: string
  /** How many identities circulate it, from the author's published tally — the same
   *  number the heart and the pin show, and NOT how many of your own channels carry it.
   *  Those are the checkmarks in the menu. */
  count: number
}) {
  const addToast = useToastStore((s) => s.addToast)
  const channels = useOwnChannels(target)
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const wrapper = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (!wrapper.current?.contains(e.target as Node)) setOpen(false)
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false)
    }
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  // Nothing to point at. Every other reason to be unable to repost — no channel of your
  // own, only the channel the post is already in — is something the menu says, because a
  // gesture that vanishes takes its COUNT with it, and the count is everybody's.
  if (!target) return null

  const carrying = channels.filter((c) => c.carries).length
  const ownsAny = useAuthStore.getState().myChannels.length > 0

  const toggle = async (c: (typeof channels)[number]) => {
    if (busy) return
    setBusy(c.channelID)
    const id = crypto.randomUUID()
    const command = c.carries
      ? ({ verb: 'unrepost', channelID: c.channelID, target } as const)
      : ({
          verb: 'repost',
          channelID: c.channelID,
          target,
          cachedName: sourceName,
          contentHash,
        } as const)
    const answer = await call(command, id)
    if (answer.error) {
      addToast(`Could not update ${c.name}: ${answer.error.message}`)
    } else {
      // The check moves on the press, ahead of the read that will say the same — and, as
      // the Curator does, this press replaces one still pending for the same pair.
      const key = portalKey(target)
      const pending = usePendingStore.getState()
      pending.apply([
        ...pending.commands.filter(
          (p) =>
            p.id !== id &&
            !(
              (p.verb === 'repost' || p.verb === 'unrepost') &&
              p.channelID === c.channelID &&
              portalKey(p.target) === key
            ),
        ),
        {
          ...command,
          id,
          at: new Date().toISOString(),
          ...(command.verb === 'repost'
            ? { repostedAt: new Date().toISOString() }
            : {}),
        } as PendingCommand,
      ])
    }
    setBusy(null)
  }

  return (
    <div ref={wrapper} className="relative flex items-center gap-1">
      {count > 0 && (
        <span className="text-xs tabular-nums text-neutral-500">{count}</span>
      )}
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation()
          setOpen((v) => !v)
        }}
        title={carrying > 0 ? 'Circulating this' : 'Repost'}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-pressed={carrying > 0}
        aria-label="Repost"
        // Green means you circulate it, and the lit state borrows the pin's treatment:
        // dimmed at rest, waking within the owned-green family as you reach for it.
        //
        // The UNLIT state is the heart's rather than the pin's. A pin is light green even
        // when unpinned because its axis is custody, and an unpinned item is still
        // offering custody. Circulating has no such reading — you do or you don't — so an
        // untouched recycle is neutral, the way an unliked heart is.
        className={`p-1 cursor-pointer transition-all duration-300 disabled:cursor-default disabled:opacity-50 ${
          carrying > 0
            ? 'text-green-700 opacity-50 hover:opacity-100 hover:text-green-600'
            : 'text-neutral-400 hover:text-green-600'
        }`}
      >
        <Recycle className="size-5" strokeWidth={1.5} aria-hidden="true" />
      </button>

      {open && (
        <div
          role="menu"
          aria-label="Repost to"
          // Keeps its own clicks off the row behind it; every item inside is a button.
          onClick={(e) => e.stopPropagation()}
          onKeyDown={(e) => e.stopPropagation()}
          className="absolute bottom-full left-0 mb-1 z-20 min-w-56 bg-white border border-neutral-200 rounded-lg shadow-lg py-1"
        >
          <p className="px-3 py-1 text-xs uppercase tracking-wide text-neutral-500">
            Repost to
          </p>
          {channels.length === 0 && (
            <p className="px-3 py-1.5 text-sm text-neutral-500">
              {ownsAny
                ? 'No other channel to repost this to.'
                : 'Create a channel to repost.'}
            </p>
          )}
          {channels.map((c) => (
            <button
              key={c.channelID}
              type="button"
              role="menuitemcheckbox"
              aria-checked={c.carries}
              disabled={busy !== null}
              onClick={() => void toggle(c)}
              className="w-full flex items-center gap-2 px-3 py-1.5 text-sm hover:bg-neutral-50 cursor-pointer disabled:cursor-default disabled:opacity-60"
            >
              <ChannelAvatar
                channelID={c.channelID}
                channelName={c.name}
                authorHandle=""
                avatar={c.avatar}
                size="sm"
              />
              <span className="flex-1 text-left text-neutral-900 truncate">
                {c.name}
              </span>
              {busy === c.channelID ? (
                <span
                  className="size-4 rounded-full border-2 border-neutral-300 border-t-green-600 animate-spin"
                  aria-hidden
                />
              ) : (
                c.carries && (
                  <Check className="size-4 text-green-600" aria-hidden />
                )
              )}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
