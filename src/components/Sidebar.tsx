import { Plus, X } from 'lucide-react'
import { isMembersOnly } from '../core/channels'
import { call, type PendingCommand } from '../lib/api'
import { useActivity } from '../lib/hooks/useActivity'
import { useFollowing } from '../lib/hooks/useFollowing'
import { usePendingProgress } from '../lib/hooks/usePending'
import { usePendingRequests } from '../lib/hooks/usePendingRequests'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { usePendingStore, WAITING_ON_DEVICE } from '../stores/pending'
import { useToastStore } from '../stores/toast'
import { ChannelAvatar } from './channel/ChannelAvatar'
import { Invitations } from './Invitations'

const CAP = 10

type CreatingChannel = Extract<PendingCommand, { verb: 'create-channel' }>

// What a channel being set up is doing, in words. The Curator retries a failing step by
// itself, so a failure reads as retrying rather than as an end.
function settingUpStatus(
  c: CreatingChannel,
  progress: [number, number] | undefined,
): string {
  if (c.cancelled) return 'Cancelling…'
  if (c.lastError === WAITING_ON_DEVICE) {
    return 'Waiting on the device that has its images'
  }
  if (c.lastError) return "Couldn't set up yet — retrying"
  if (!c.uploaded && (c.avatar || c.cover)) {
    if (!progress) return 'Uploading…'
    const [sent, expected] = progress
    return `Uploading · ${Math.min(99, Math.floor((sent / Math.max(expected, 1)) * 100))}%`
  }
  return 'Setting up…'
}

// Section header in the muted uppercase style shared with the right sidebar's
// "Recent pins" etc. The title itself links to the full management view
// (replacing the old per-section "See all"); the trailing + is the add action
// (create a channel / open a link to one) — always available even when empty.
function SectionHeader({
  title,
  addLabel,
  onAdd,
  onTitleClick,
}: {
  title: string
  addLabel: string
  onAdd: () => void
  onTitleClick: () => void
}) {
  return (
    <div className="flex items-center justify-between gap-2 px-3">
      <h2>
        <button
          type="button"
          onClick={onTitleClick}
          className="text-xs font-semibold tracking-wide uppercase text-neutral-500 hover:text-neutral-900 transition-colors cursor-pointer"
        >
          {title}
        </button>
      </h2>
      <button
        type="button"
        onClick={onAdd}
        title={addLabel}
        aria-label={addLabel}
        className="text-neutral-400 hover:text-neutral-900 transition-colors cursor-pointer"
      >
        <Plus className="size-4" />
      </button>
    </div>
  )
}

/** The Activity entry and its unread count. Its own component so the count is read only
 *  where the entry is drawn. */
function ActivityEntry({
  onActivity,
  active,
}: {
  onActivity: () => void
  active?: boolean
}) {
  const unread = useActivity(0)?.unread ?? 0
  return (
    <button
      type="button"
      onClick={onActivity}
      className="w-full px-3 py-2 text-sm font-medium rounded-md transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center justify-between gap-2 text-left"
    >
      <span className="flex-1">Activity</span>
      {unread > 0 && (
        <span
          title="New since you last looked"
          className="shrink-0 min-w-4 px-1 text-[10px] font-medium text-center text-white bg-neutral-900 rounded-full"
        >
          {unread}
        </span>
      )}
      {active && (
        <span
          aria-hidden="true"
          className="size-1.5 rounded-full bg-neutral-900 shrink-0"
        />
      )}
    </button>
  )
}

export function Sidebar({
  onHome,
  onProfile,
  onActivity,
  onCurate,
  onSettings,
  onCreate,
  onOpenLink,
  onSeeAll,
  onChannelClick,
  activeHome,
  activeProfile,
  activeActivity,
  activeCurate,
  activeSettings,
  activeChannelID,
}: {
  onHome: () => void
  // Only wired when the user has an atproto handle (Bluesky signed-in).
  // Just-Reading users see the rest of the sidebar but not this entry.
  onProfile?: () => void
  // What has happened to you. Optional only so a test drawing the sidebar for something
  // else need not stand up Activity.
  onActivity?: () => void
  onCurate: () => void
  onSettings: () => void
  onCreate: () => void
  // Opens the address bar. Navigation, not a way to acquire a channel — what relation
  // to have with what it opens is decided on the page it lands on.
  onOpenLink: () => void
  onSeeAll: () => void
  onChannelClick: (authorHandle: string, channelID: string) => void
  activeHome?: boolean
  activeProfile?: boolean
  activeActivity?: boolean
  activeCurate?: boolean
  activeSettings?: boolean
  activeChannelID?: string
}) {
  const myChannels = useAuthStore((s) => s.myChannels)
  const manifests = useFeedStore((s) => s.manifests)
  const gone = useFeedStore((s) => s.gone)

  const pendingCommands = usePendingStore((s) => s.commands)
  const uploadProgress = usePendingProgress()
  const addToast = useToastStore((s) => s.addToast)

  const ownedChannelIDs = new Set(myChannels.map((c) => c.channelID))
  // People waiting on your answer, per private channel: a count on its row, which is the
  // whole of how a request draws attention — no notification.
  const pending = usePendingRequests()
  // Channels still being set up, drawn from the Curator's pending commands rather than
  // from settings. A channel enters settings only once its manifest is published, because
  // settings is what the identity loop advertises — so without this the sidebar would say
  // nothing about a channel for as long as its images upload. Keyed by the channelID the
  // command answered, so the moment the channel is recorded the real entry takes the same
  // slot and this one drops out.
  const settingUp = pendingCommands
    .filter(
      (c): c is CreatingChannel =>
        c.verb === 'create-channel' && !ownedChannelIDs.has(c.channelID),
    )
    .sort((a, b) => b.at.localeCompare(a.at))

  async function cancelCreate(c: CreatingChannel) {
    const answer = await call({ verb: 'cancel', commandID: c.id })
    if (answer.error) {
      addToast(`Couldn't cancel: ${answer.error.message}`)
      return
    }
    const pending = usePendingStore.getState()
    pending.apply(
      pending.commands.map((p) =>
        p.id === c.id ? { ...p, cancelled: true } : p,
      ),
    )
  }
  const channelsToShow = [...myChannels]
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
    .slice(0, CAP)
  // Owned channels live under Channels, so `useFollowing` leaves them out of this list.
  const subsToShow = useFollowing().slice(0, CAP)

  return (
    <aside className="w-full lg:w-60 shrink-0 border border-neutral-200 rounded-lg bg-white p-3 lg:max-h-full lg:overflow-y-auto">
      <section>
        <button
          type="button"
          onClick={onHome}
          className="w-full px-3 py-2 text-sm font-medium rounded-md transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center justify-between gap-2 text-left"
        >
          <span>Home</span>
          {activeHome && (
            <span
              aria-hidden="true"
              className="size-1.5 rounded-full bg-neutral-900 shrink-0"
            />
          )}
        </button>
        {onProfile && (
          <button
            type="button"
            onClick={onProfile}
            className="w-full px-3 py-2 text-sm font-medium rounded-md transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center justify-between gap-2 text-left"
          >
            <span>Profile</span>
            {activeProfile && (
              <span
                aria-hidden="true"
                className="size-1.5 rounded-full bg-neutral-900 shrink-0"
              />
            )}
          </button>
        )}
        {onActivity && (
          <ActivityEntry onActivity={onActivity} active={activeActivity} />
        )}
        <button
          type="button"
          onClick={onCurate}
          className="w-full px-3 py-2 text-sm font-medium rounded-md transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center justify-between gap-2 text-left"
        >
          <span>Curate</span>
          {activeCurate && (
            <span
              aria-hidden="true"
              className="size-1.5 rounded-full bg-neutral-900 shrink-0"
            />
          )}
        </button>
        <button
          type="button"
          onClick={onSettings}
          className="w-full px-3 py-2 text-sm font-medium rounded-md transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center justify-between gap-2 text-left"
        >
          <span>Settings</span>
          {activeSettings && (
            <span
              aria-hidden="true"
              className="size-1.5 rounded-full bg-neutral-900 shrink-0"
            />
          )}
        </button>
      </section>

      <section className="space-y-2 mt-6">
        <SectionHeader
          title="Channels"
          addLabel="Create a channel"
          onAdd={onCreate}
          onTitleClick={onSeeAll}
        />
        {channelsToShow.length + settingUp.length > 0 && (
          <ul aria-label="Your channels">
            {settingUp.map((c) => {
              const failing = !!c.lastError && c.lastError !== WAITING_ON_DEVICE
              return (
                <li
                  key={c.channelID}
                  aria-busy={!failing}
                  className="px-3 py-1.5 text-sm rounded flex items-center gap-2"
                >
                  {failing ? (
                    <ChannelAvatar
                      channelID={c.channelID}
                      channelName={c.name}
                      authorHandle=""
                      size="xs"
                    />
                  ) : (
                    <span
                      aria-hidden="true"
                      className="size-5 shrink-0 flex items-center justify-center"
                    >
                      <span className="block size-3.5 rounded-full border-2 border-neutral-300 border-t-green-600 animate-spin" />
                    </span>
                  )}
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-neutral-900">
                      {c.name}
                    </span>
                    <span
                      // The error in full on hover: the row has room for the fact of
                      // the failure, and the message is for whoever wants the detail.
                      title={failing ? c.lastError : undefined}
                      className={`block text-[10px] truncate ${failing ? 'text-red-600' : 'text-green-700 animate-pulse'}`}
                    >
                      {settingUpStatus(c, uploadProgress[c.id])}
                    </span>
                  </span>
                  {!c.committed && !c.cancelled && (
                    <button
                      type="button"
                      onClick={() => void cancelCreate(c)}
                      title="Cancel"
                      aria-label={`Cancel setting up ${c.name}`}
                      className="p-1 rounded text-neutral-400 hover:text-neutral-900 hover:bg-neutral-100 cursor-pointer shrink-0"
                    >
                      <X className="size-3" aria-hidden="true" />
                    </button>
                  )}
                </li>
              )
            })}
            {channelsToShow.map((c) => {
              const active = c.channelID === activeChannelID
              return (
                <li key={c.channelID}>
                  <button
                    type="button"
                    // The channel view resolves K by channelID (from your subs),
                    // so the authorHandle arg isn't load-bearing — pass empty.
                    onClick={() => onChannelClick('', c.channelID)}
                    className="w-full px-3 py-1.5 text-sm rounded transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center gap-2 text-left"
                  >
                    <ChannelAvatar
                      channelID={c.channelID}
                      channelName={c.name}
                      authorHandle=""
                      avatar={manifests[c.channelID]?.avatar}
                      size="xs"
                    />
                    <span className="truncate flex-1">{c.name}</span>
                    {(pending?.get(c.channelID)?.length ?? 0) > 0 && (
                      <span
                        title="People asking to read this channel"
                        className="shrink-0 min-w-4 px-1 text-[10px] font-medium text-center text-white bg-neutral-900 rounded-full"
                      >
                        {pending?.get(c.channelID)?.length}
                      </span>
                    )}
                    {active && (
                      <span
                        aria-hidden="true"
                        className="size-1.5 rounded-full bg-neutral-900 shrink-0"
                      />
                    )}
                  </button>
                </li>
              )
            })}
          </ul>
        )}
      </section>

      <Invitations />

      <section className="space-y-2 mt-3">
        {/* Every channel you follow or watch, which is what you follow at either
            visibility. Titled for the superset, and the private ones say so on the
            row — the profile's Following is the PUBLIC subset of this, which is a
            different claim for a different audience. */}
        <SectionHeader
          title="Following"
          addLabel="Open a Pin link"
          onAdd={onOpenLink}
          onTitleClick={onSeeAll}
        />
        {subsToShow.length > 0 && (
          <ul aria-label="Channels you follow or watch">
            {subsToShow.map((s) => {
              const active = s.channelID === activeChannelID
              // The feed's verdict for a channel it reads; the sighting's for one it no
              // longer does (a followed channel its author stopped listing).
              const goneWhy = gone[s.channelID] ?? s.gone
              // Public unless nothing in the directory claims it. Marking the PRIVATE
              // ones because public is what the heading already says, so the exception
              // is the thing worth showing. A members-only channel this identity can read
              // — private or secret — is followed rather than watched: reading it means it
              // was let in, and a member who watches IS a follower. Its follow is never an
              // edge in the directory, since that would publish who belongs to it.
              const watchingOnly =
                !s.followed &&
                !isMembersOnly(manifests[s.channelID]?.visibility)
              return (
                <li key={s.channelID}>
                  <button
                    type="button"
                    // The channel view finds the key by channelID, from what you read,
                    // so no author handle is needed — pass empty.
                    onClick={() => onChannelClick('', s.channelID)}
                    className="w-full px-3 py-1.5 text-sm rounded transition-colors cursor-pointer text-neutral-700 hover:text-neutral-900 hover:bg-neutral-50 flex items-center gap-2 text-left"
                  >
                    <ChannelAvatar
                      channelID={s.channelID}
                      channelName={s.name}
                      authorHandle=""
                      avatar={manifests[s.channelID]?.avatar}
                      size="xs"
                    />
                    <span className="truncate flex-1">{s.name}</span>
                    {goneWhy ? (
                      <span
                        title={
                          goneWhy === 'deleted'
                            ? 'Its author deleted this channel'
                            : 'This channel is no longer available'
                        }
                        className="shrink-0 text-[10px] uppercase tracking-wide text-neutral-400"
                      >
                        {goneWhy === 'deleted' ? 'Deleted' : 'Unavailable'}
                      </span>
                    ) : (
                      watchingOnly && (
                        <span
                          title="Watching — private, and nobody can read it off you"
                          className="shrink-0 text-[10px] uppercase tracking-wide text-neutral-400"
                        >
                          Watching
                        </span>
                      )
                    )}
                    {active && (
                      <span
                        aria-hidden="true"
                        className="size-1.5 rounded-full bg-neutral-900 shrink-0"
                      />
                    )}
                  </button>
                </li>
              )
            })}
          </ul>
        )}
      </section>
    </aside>
  )
}
