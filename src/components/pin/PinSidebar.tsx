import { Box, CheckCircle2, HardDrive, RotateCw, Search, X } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import type { ItemRef } from '../../core/types'
import { call, type PendingCommand } from '../../lib/api'
import { formatBytes } from '../../lib/format'
import { useFadeCancelUnpin } from '../../lib/hooks/useFadeCancelUnpin'
import { uploadsBytes, usePendingProgress } from '../../lib/hooks/usePending'
import { type Action, useActionStore } from '../../stores/actionQueue'
import { useAuthStore } from '../../stores/auth'
import { useComposeStore } from '../../stores/compose'
import { useFeedStore } from '../../stores/feed'
import {
  usePendingStore,
  WAITING_ON_DEVICE,
  WAITING_ON_EARLIER_EDIT,
} from '../../stores/pending'
import { type PinnedItemRef, usePinStore } from '../../stores/pin'
import { useStorageActivityStore } from '../../stores/storageActivity'
import { useToastStore } from '../../stores/toast'
import { PinIcon } from './PinIcon'

/** A command the Curator has accepted and not finished. A publish or an edit can be
 *  cancelled until it is: the Curator gives back what it uploaded. */
function PendingRow({
  command: c,
  progress,
}: {
  command: PendingCommand
  /** Shards sent and expected, while this device uploads it. */
  progress?: [number, number]
}) {
  const addToast = useToastStore((s) => s.addToast)
  const uploads = uploadsBytes(c)
  const title =
    c.verb === 'publish-post'
      ? 'Publishing a post'
      : c.verb === 'edit-post'
        ? 'Saving a post'
        : c.verb === 'comment'
          ? 'Posting a comment'
          : c.verb === 'set-profile-images'
            ? 'Saving profile images'
            : c.verb === 'edit-channel'
              ? 'Saving a channel'
              : c.verb === 'block'
                ? 'Blocking'
                : c.verb === 'unblock'
                  ? 'Unblocking'
                  : c.verb === 'delete-channel'
                    ? 'Deleting a channel'
                    : c.verb === 'remove-file'
                      ? 'Removing a file'
                      : c.verb === 'repost'
                        ? 'Reposting'
                        : c.verb === 'unrepost'
                          ? 'Removing a repost'
                          : 'Deleting a post'
  const status = c.cancelled
    ? 'Cancelling…'
    : c.lastError === WAITING_ON_DEVICE
      ? 'Waiting on the device that has its files'
      : c.lastError === WAITING_ON_EARLIER_EDIT
        ? 'Waiting on an earlier save of this channel'
        : c.lastError
          ? `Retrying — ${c.lastError}`
          : uploads && 'uploaded' in c
            ? c.uploaded
              ? c.verb === 'comment'
                ? 'Adding it…'
                : c.verb === 'set-profile-images'
                  ? 'Updating your profile…'
                  : c.verb === 'edit-channel'
                    ? 'Updating the channel…'
                    : c.verb === 'edit-post'
                      ? 'Updating its channel…'
                      : 'Adding it to its channel…'
              : progress
                ? `Uploading ${percentOf(progress)}%`
                : 'Uploading…'
            : c.verb === 'repost' ||
                c.verb === 'unrepost' ||
                c.verb === 'remove-file'
              ? 'Updating its channel…'
              : c.verb === 'block'
                ? 'Taking your side down…'
                : c.verb === 'unblock'
                  ? 'Putting your side back…'
                  : 'Taking it down everywhere…'
  const failing =
    !c.cancelled &&
    !!c.lastError &&
    c.lastError !== WAITING_ON_DEVICE &&
    c.lastError !== WAITING_ON_EARLIER_EDIT
  // A channel edit is published once committed, and a cancel is refused from there.
  const cancellable =
    uploads && !c.cancelled && !('committed' in c && c.committed)

  async function cancel() {
    const answer = await call({ verb: 'cancel', commandID: c.id })
    if (answer.error) {
      addToast(`Couldn't cancel: ${answer.error.message}`)
      return
    }
    // Gone from the feed on the press, ahead of the read that will say the same.
    const pending = usePendingStore.getState()
    pending.apply(
      pending.commands.map((p) =>
        p.id === c.id ? { ...p, cancelled: true } : p,
      ),
    )
  }

  return (
    <li className="px-2 py-1.5 rounded space-y-1 bg-neutral-50/60">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="text-xs font-medium text-neutral-900 truncate">
            {title}
          </p>
          <p
            className={`text-[10px] truncate ${failing ? 'text-red-600' : 'text-neutral-500'}`}
          >
            {status}
          </p>
        </div>
        {cancellable && (
          <button
            type="button"
            onClick={() => void cancel()}
            title="Cancel"
            aria-label={`Cancel ${title.toLowerCase()}`}
            className="p-1 rounded text-neutral-400 hover:text-neutral-900 hover:bg-neutral-100 shrink-0"
          >
            <X className="size-3" aria-hidden="true" />
          </button>
        )}
      </div>
      {progress && !c.cancelled && (
        <div
          role="progressbar"
          aria-label={title}
          aria-valuenow={percentOf(progress)}
          className="h-1 rounded-full bg-neutral-200 overflow-hidden"
        >
          <div
            className="h-full bg-green-600 transition-[width] duration-200"
            style={{ width: `${Math.max(2, percentOf(progress))}%` }}
          />
        </div>
      )}
    </li>
  )
}

/** Shards sent of those expected as a whole percentage, held under 100 until the upload
 *  answers: the count expected is an estimate and can be passed. */
function percentOf([sent, expected]: [number, number]): number {
  return Math.min(99, Math.floor((sent / Math.max(expected, 1)) * 100))
}

function itemTitle(item: ItemRef): string {
  if (item.title) return item.title
  if (item.summary) return item.summary
  return '(untitled)'
}

export const PIN_ITEM_DRAG_TYPE = 'application/x-pin-item'

function isDraggableItem(item: ItemRef): boolean {
  return item.type !== 'text'
}

function itemTypeLabel(item: ItemRef): string {
  if (item.type === 'text') return 'Post'
  return item.type.charAt(0).toUpperCase() + item.type.slice(1)
}

type LibraryEntry = {
  item: ItemRef
  channel: {
    channelID: string
    name: string
    authorHandle: string
  }
  isOwn: boolean
  pinnedAt?: string
}

function taskStateLabel(action: Action): string {
  switch (action.state) {
    case 'pending':
      return 'Queued'
    case 'running':
      return action.phase ?? 'Working'
    case 'success':
      return action.successLabel
    default:
      return 'Failed'
  }
}

export function PinSidebar({
  onItemClick,
  onStorageClick,
}: {
  onItemClick?: (ref: PinnedItemRef) => void
  onStorageClick?: () => void
}) {
  const client = useAuthStore((s) => s.client)
  const myChannels = useAuthStore((s) => s.myChannels)
  const account = usePinStore((s) => s.account)
  const pinned = usePinStore((s) => s.pinned)
  const isPinning = usePinStore((s) => s.isPinning)
  const channelPins = usePinStore((s) => s.channelPins)
  const tasks = useActionStore((s) => s.actions)
  // Commands the Curator is finishing, from any device of this identity. It retries them
  // itself, so a row has nothing to offer but what is happening and, while failing, why.
  // A channel being created is shown where the channel will be, in the left sidebar's
  // Channels list, with its own cancel — so it is left out here rather than shown twice.
  const pendingCommands = usePendingStore((s) => s.commands).filter(
    (c) => c.verb !== 'create-channel',
  )
  const uploadProgress = usePendingProgress()
  const retryTask = useActionStore((s) => s.retry)
  const removeTask = useActionStore((s) => s.remove)
  const feedEntries = useFeedStore((s) => s.entries)
  const armedItem = useComposeStore((s) => s.armedItem)
  const toggleArm = useComposeStore((s) => s.toggle)
  const disarm = useComposeStore((s) => s.disarm)
  const storageActive = useStorageActivityStore(
    (s) => s.running || s.savingSettings,
  )
  const [query, setQuery] = useState('')
  // Click-pin → opacity transitions to 0 over FADE_MS, then unpin commits.
  // Re-click during the fade cancels (clean undo). Shared with MyStorage's
  // tile pin via the hook.
  const FADE_MS = 1500
  const { removingURLs, toggle: togglePinFade } = useFadeCancelUnpin({
    fadeMs: FADE_MS,
  })
  // Rows that have just appeared since the last render — `animate-pin-enter`
  // class drives a CSS keyframe fade-in over the same FADE_MS as removal.
  // knownURLsRef is the set of URLs already settled; initializedRef gates
  // off the first render (so we don't animate every existing row on mount).
  const [enteringURLs, setEnteringURLs] = useState<Set<string>>(new Set())
  const knownURLsRef = useRef<Set<string>>(new Set())
  const initializedRef = useRef(false)

  // Esc clears the armed state regardless of focus — once you've loaded
  // an item, you can always abandon it. Scoped to whenever the sidebar
  // is mounted, which is "every middle-gutter screen" per FormCard.
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (e.key === 'Escape' && armedItem) {
        disarm()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [armedItem, disarm])

  const inFlight = [...tasks].sort((a, b) =>
    b.createdAt.localeCompare(a.createdAt),
  )

  const myChannelIDSet = useMemo(
    () => new Set(myChannels.map((c) => c.channelID)),
    [myChannels],
  )

  // External pins (everything you pinned outside your own channels —
  // including LIBRARY_CHANNEL drops). Sorted newest-pinned first. The
  // empty-query default shows the first RECENT_LIMIT of these; the
  // search path uses the full unsliced list as one source.
  const RECENT_LIMIT = 5
  const externalPins = useMemo<LibraryEntry[]>(() => {
    return pinned
      .filter((p) => !myChannelIDSet.has(p.channel.channelID))
      .map((p) => ({
        item: p.item,
        channel: p.channel,
        isOwn: false,
        pinnedAt: p.pinnedAt,
      }))
      .sort((a, b) => (b.pinnedAt ?? '').localeCompare(a.pinnedAt ?? ''))
  }, [pinned, myChannelIDSet])

  // Own-channel items — your own publishes pin under your AppKey too, but
  // they don't appear in pinStore.pinned (that's the curated "I pinned
  // this" list). feedStore.entries is the source for own-channel content.
  const ownItems = useMemo<LibraryEntry[]>(() => {
    return feedEntries
      .filter((e) => myChannelIDSet.has(e.channel.channelID))
      .map((e) => ({
        item: e.item,
        channel: {
          channelID: e.channel.channelID,
          name: e.channel.name,
          authorHandle: e.channel.authorHandle,
        },
        isOwn: true,
      }))
  }, [feedEntries, myChannelIDSet])

  const q = query.trim().toLowerCase()

  // Empty query → recent external pins (5-item quick-access tail).
  // Non-empty → case-insensitive substring match across title / summary /
  // filename / channel name / author handle / type label, sorted newest
  // first, union of own + external. Pure client-side; no debounce.
  const displayList = useMemo<LibraryEntry[]>(() => {
    if (!q) return externalPins.slice(0, RECENT_LIMIT)
    function matches(e: LibraryEntry): boolean {
      const fields = [
        itemTitle(e.item),
        e.item.title,
        e.item.summary ?? '',
        e.item.filename ?? '',
        e.channel.name,
        e.channel.authorHandle,
        itemTypeLabel(e.item),
      ]
      return fields.some((f) => f.toLowerCase().includes(q))
    }
    return [...externalPins, ...ownItems]
      .filter(matches)
      .sort((a, b) =>
        (b.pinnedAt ?? b.item.publishedAt).localeCompare(
          a.pinnedAt ?? a.item.publishedAt,
        ),
      )
  }, [q, externalPins, ownItems])

  // rawContentBytes is the actual byte total across every pinned object in
  // scope (computed by walking objectEvents + summing slab lengths), so it
  // accounts for everything Sia is storing for the user — post bodies,
  // attachments, channel covers, profile assets, settings — without any
  // schema-field-summing guesswork. Slab-allocation vocabulary belongs in
  // My Storage proper, not on this calm-sidebar surface.
  const pct =
    account && account.maxPinnedData > 0
      ? Math.min(100, (account.rawContentBytes / account.maxPinnedData) * 100)
      : 0

  // Detect rows that just appeared in displayList — apply the
  // animate-pin-enter class for FADE_MS so they fade in symmetrically
  // with the click-to-unpin fade-out. The first render is special-cased:
  // every visible URL gets marked "known" without animating, so we don't
  // wash everything in on initial mount.
  useEffect(() => {
    if (!initializedRef.current) {
      for (const e of displayList) knownURLsRef.current.add(e.item.itemURL)
      initializedRef.current = true
      return
    }
    const newURLs: string[] = []
    for (const e of displayList) {
      const url = e.item.itemURL
      if (!knownURLsRef.current.has(url)) {
        newURLs.push(url)
        knownURLsRef.current.add(url)
      }
    }
    if (newURLs.length === 0) return
    setEnteringURLs((prev) => {
      const next = new Set(prev)
      for (const url of newURLs) next.add(url)
      return next
    })
    const id = setTimeout(() => {
      setEnteringURLs((prev) => {
        const next = new Set(prev)
        for (const url of newURLs) next.delete(url)
        return next
      })
    }, FADE_MS)
    return () => clearTimeout(id)
  }, [displayList])

  function handlePinIconClick(e: React.MouseEvent, url: string) {
    e.stopPropagation()
    togglePinFade(url)
  }

  return (
    <aside className="w-full lg:w-64 lg:ml-auto shrink-0 border border-neutral-200 rounded-lg bg-white p-3 space-y-5 lg:max-h-full lg:overflow-y-auto">
      <section>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: clickable region wraps a heading + progress bar; a button element would nest a heading inside an interactive control, and it carries its own keyboard handler */}
        <div
          role={onStorageClick ? 'button' : undefined}
          tabIndex={onStorageClick ? 0 : undefined}
          onClick={onStorageClick}
          onKeyDown={
            onStorageClick
              ? (e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault()
                    onStorageClick()
                  }
                }
              : undefined
          }
          className={`-mx-1 px-2 py-1.5 rounded-md space-y-2 transition-colors ${
            onStorageClick ? 'cursor-pointer hover:bg-neutral-50' : ''
          }`}
        >
          <div className="flex items-center gap-2">
            <HardDrive
              className="size-3.5 text-neutral-500"
              aria-hidden="true"
            />
            <h2 className="text-xs font-semibold tracking-wide uppercase text-neutral-500">
              My Storage
            </h2>
          </div>
          <div className="space-y-2">
            <div className="h-1.5 rounded-full bg-neutral-100 overflow-hidden">
              <div
                className="h-full bg-green-600 transition-[width] duration-300"
                style={{ width: `${pct}%` }}
              />
            </div>
            {account ? (
              <div className="flex items-center justify-between text-xs">
                <span className="flex items-center gap-1.5">
                  <span className="text-neutral-900 font-medium">
                    {formatBytes(account.rawContentBytes)}
                  </span>
                  {/* Always rendered to reserve layout space — opacity toggles
                      so the size number doesn't shift when packing starts. */}
                  <Box
                    className={`size-3.5 text-neutral-500 transition-opacity duration-300 ${
                      storageActive ? 'opacity-100' : 'opacity-0'
                    }`}
                    aria-hidden={!storageActive}
                    aria-label={storageActive ? 'Saving to Sia' : undefined}
                  />
                </span>
                <span className="text-neutral-500">
                  {formatBytes(account.maxPinnedData)}
                </span>
              </div>
            ) : (
              <p className="text-xs text-neutral-500">Loading…</p>
            )}
          </div>
        </div>
      </section>

      {Object.keys(channelPins).length > 0 && (
        <section className="space-y-2">
          <h2 className="text-xs font-semibold tracking-wide uppercase text-neutral-500 px-1">
            Pinning channels
          </h2>
          <ul aria-label="Channel pins in flight">
            {Object.values(channelPins).map((job) => {
              const pct = job.total > 0 ? (job.done / job.total) * 100 : 0
              return (
                <li
                  key={job.channelID}
                  className="px-2 py-1.5 rounded space-y-1 bg-neutral-50/60"
                >
                  <div className="min-w-0">
                    <p className="text-xs font-medium text-neutral-900 truncate">
                      {job.channelName}
                    </p>
                    <p className="text-[10px] text-neutral-500 truncate">
                      {job.mode === 'unpin' ? 'Unpinning' : 'Pinning'}{' '}
                      {job.done}/{job.total}
                    </p>
                  </div>
                  <div className="h-1 rounded-full bg-neutral-200 overflow-hidden">
                    <div
                      className="h-full bg-green-600 transition-[width] duration-200"
                      style={{ width: `${Math.max(2, pct)}%` }}
                    />
                  </div>
                </li>
              )
            })}
          </ul>
        </section>
      )}

      {(inFlight.length > 0 || pendingCommands.length > 0) && (
        <section className="space-y-2">
          <h2 className="text-xs font-semibold tracking-wide uppercase text-neutral-500 px-1">
            In flight
          </h2>
          <ul aria-label="Upload queue">
            {pendingCommands.map((c) => (
              <PendingRow
                key={c.id}
                command={c}
                progress={uploadProgress[c.id]}
              />
            ))}
            {inFlight.map((task) => {
              const stateColor =
                task.state === 'failed'
                  ? 'text-red-600'
                  : task.state === 'success'
                    ? 'text-green-600'
                    : 'text-neutral-500'
              const showProgress = task.state === 'running'
              return (
                <li
                  key={task.id}
                  className="px-2 py-1.5 rounded space-y-1 bg-neutral-50/60"
                >
                  <div className="flex items-start gap-2">
                    <div className="min-w-0 flex-1">
                      <p className="text-xs font-medium text-neutral-900 truncate">
                        {task.title}
                      </p>
                      <p className={`text-[10px] ${stateColor} truncate`}>
                        {taskStateLabel(task)}
                        {task.state === 'success' && (
                          <CheckCircle2 className="inline size-3 ml-1 align-text-bottom" />
                        )}
                        {task.error ? ` — ${task.error}` : ''}
                      </p>
                    </div>
                    <div className="flex items-center gap-0.5 shrink-0">
                      {task.state === 'failed' && (
                        <button
                          type="button"
                          onClick={() => retryTask(task.id)}
                          title="Retry"
                          aria-label={`Retry ${task.title}`}
                          className="p-1 rounded text-neutral-400 hover:text-neutral-900 hover:bg-neutral-100"
                        >
                          <RotateCw className="size-3" aria-hidden="true" />
                        </button>
                      )}
                      {task.state !== 'running' && (
                        <button
                          type="button"
                          onClick={() => removeTask(task.id)}
                          title="Dismiss"
                          aria-label={`Dismiss ${task.title}`}
                          className="p-1 rounded text-neutral-400 hover:text-neutral-900 hover:bg-neutral-100"
                        >
                          <X className="size-3" aria-hidden="true" />
                        </button>
                      )}
                    </div>
                  </div>
                  {showProgress && (
                    <div className="h-1 rounded-full bg-neutral-200 overflow-hidden">
                      <div
                        className="h-full bg-green-600 transition-[width] duration-200"
                        style={{ width: `${Math.max(2, task.progress)}%` }}
                      />
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        </section>
      )}

      <section className="-mx-3 -mb-3">
        {/* Search input IS the divider between the storage card / in-flight
            section above and the library list below — no separate top
            border on the section; the input's own borders (top + bottom)
            do the dividing work, with the field's height giving the
            divider visual weight beyond a 1px line. Focus turns those
            borders Pin-green. */}
        <div className="relative">
          <Search
            className="absolute left-3 top-1/2 -translate-y-1/2 size-3 text-neutral-400 pointer-events-none"
            aria-hidden="true"
          />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search My Pins"
            aria-label="Search My Pins"
            className="w-full pl-7 pr-2 py-2 text-xs bg-white border-0 border-y border-neutral-200 focus:outline-none focus:border-green-600 placeholder-neutral-400"
          />
        </div>
        {/* Dynamic title labels what's below the input. The swap from
            "Recent pins" → "Search results" is the feedback signal that
            the list mode changed because of your typing; a static label
            wouldn't earn its keep, but the state-change does. */}
        <h2 className="text-xs font-semibold tracking-wide uppercase text-neutral-500 px-3 pt-3 pb-1">
          {q ? 'Search results' : 'Recent pins'}
        </h2>
        {displayList.length === 0 ? (
          <p className="text-xs text-neutral-500 px-3 py-2">
            {q
              ? 'No matches.'
              : 'Pin items from other channels to keep them here.'}
          </p>
        ) : (
          <ul aria-label="Library items">
            {displayList.map((entry) => {
              const url = entry.item.itemURL
              const busy = isPinning(url)
              const draggable = isDraggableItem(entry.item)
              const dragPayload: PinnedItemRef = {
                item: entry.item,
                channel: entry.channel,
                objectID: '',
                pinnedAt: entry.pinnedAt ?? '',
              }
              const armed = armedItem?.item.itemURL === url
              const removing = removingURLs.has(url)
              const entering = enteringURLs.has(url)
              return (
                <li
                  key={`${entry.channel.channelID}:${entry.item.publishedAt}`}
                >
                  {/* biome-ignore lint/a11y/useSemanticElements: row contains nested interactive buttons (title link, unpin pin) so a button element would nest interactives */}
                  <div
                    role="button"
                    tabIndex={0}
                    data-pin-item-row="true"
                    draggable={draggable}
                    onDragStart={
                      draggable
                        ? (e) => {
                            e.dataTransfer.effectAllowed = 'copy'
                            e.dataTransfer.setData(
                              PIN_ITEM_DRAG_TYPE,
                              JSON.stringify(dragPayload),
                            )
                          }
                        : undefined
                    }
                    onClick={() => toggleArm(dragPayload)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault()
                        toggleArm(dragPayload)
                      }
                    }}
                    title={
                      armed
                        ? 'Click again to unload · Esc cancels'
                        : 'Click to load as a link target'
                    }
                    className={`px-3 py-2 transition-opacity duration-1500 cursor-pointer flex items-start gap-2 ${
                      armed ? 'bg-[#FDF1CC]' : 'hover:bg-neutral-50'
                    } ${removing ? 'opacity-0' : 'opacity-100'} ${
                      entering ? 'animate-pin-enter' : ''
                    }`}
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      {onItemClick ? (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation()
                            onItemClick(dragPayload)
                          }}
                          className="block max-w-full text-xs font-medium text-neutral-900 truncate text-left hover:underline cursor-pointer"
                        >
                          {itemTitle(entry.item)}
                        </button>
                      ) : (
                        <p className="text-xs font-medium text-neutral-900 truncate">
                          {itemTitle(entry.item)}
                        </p>
                      )}
                      <p className="text-[10px] text-neutral-500 truncate">
                        {entry.channel.name} · {itemTypeLabel(entry.item)}
                      </p>
                    </div>
                    {!entry.isOwn && (
                      <button
                        type="button"
                        onClick={(e) => handlePinIconClick(e, url)}
                        disabled={busy || !client}
                        title={removing ? 'Click to undo · Pin back' : 'Unpin'}
                        aria-label={
                          removing
                            ? `Re-pin ${itemTitle(entry.item)}`
                            : `Unpin ${itemTitle(entry.item)}`
                        }
                        // Owned-green dim/wake, same axis as the post PinButton
                        // (these are all items you've pinned). The row-level
                        // 1500ms fade-to-undo is a separate layer, untouched.
                        className="shrink-0 self-center p-1 rounded cursor-pointer transition-all duration-300 text-green-700 opacity-50 hover:opacity-100 hover:text-green-600 disabled:opacity-50"
                      >
                        {busy ? (
                          <span className="block size-5 border-2 border-neutral-300 border-t-neutral-600 rounded-full animate-spin" />
                        ) : (
                          <PinIcon
                            className={removing ? '' : 'fill-current'}
                            aria-hidden="true"
                          />
                        )}
                      </button>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </section>
    </aside>
  )
}
