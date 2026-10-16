import { useState } from 'react'
import { useIdentityName } from '../lib/hooks/useIdentityName'
import { useModeration } from '../lib/hooks/useModeration'
import { setModeration } from '../lib/moderation'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useToastStore } from '../stores/toast'
import { UnblockDialog } from './BlockDialog'
import { PersonRow } from './PersonRow'

// Everybody this identity has muted or blocked, and the way to undo each. The only place
// they are all listed: a muted person no longer appears anywhere else to be unmuted from.

/** The unblock dialog, naming them as they name themselves. */
function UnblockNamed({ did, onClose }: { did: string; onClose: () => void }) {
  return (
    <UnblockDialog did={did} name={useIdentityName(did)} onClose={onClose} />
  )
}

const pill =
  'shrink-0 mr-3 px-2.5 py-1 text-xs font-medium text-neutral-700 bg-neutral-100 hover:bg-neutral-200 rounded-full cursor-pointer'

export function MutedAndBlocked({
  onHandleClick,
}: {
  onHandleClick: (handle: string) => void
}) {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const manifests = useFeedStore((s) => s.manifests)
  const addToast = useToastStore((s) => s.addToast)
  const moderation = useModeration()
  const [unblocking, setUnblocking] = useState<string | null>(null)

  if (!moderation) return null
  const blocked = Object.keys(moderation.blocked)
  const empty =
    blocked.length === 0 &&
    moderation.mutedPeople.length === 0 &&
    moderation.mutedChannels.length === 0

  async function unmute(list: 'mute-person' | 'mute-channel', id: string) {
    if (!storedKeyHex) return
    try {
      await setModeration(storedKeyHex, list, id, false)
    } catch (e) {
      addToast(`Couldn’t unmute: ${String(e)}`)
    }
  }

  const group = (heading: string, rows: React.ReactNode) => (
    <div className="space-y-1">
      <h3 className="text-xs font-medium text-neutral-500">{heading}</h3>
      <div className="divide-y divide-neutral-100">{rows}</div>
    </div>
  )

  return (
    <section className="border border-neutral-200 rounded-lg p-4 space-y-3">
      <h2 className="text-sm font-semibold text-neutral-900">
        Muted and blocked
      </h2>
      {empty && (
        <p className="text-xs text-neutral-400">Nobody muted or blocked.</p>
      )}
      {blocked.length > 0 &&
        group(
          'Blocked',
          blocked.map((did) => (
            <PersonRow
              key={did}
              didDht={did}
              onHandleClick={onHandleClick}
              action={
                <button
                  type="button"
                  className={pill}
                  onClick={() => setUnblocking(did)}
                >
                  Unblock
                </button>
              }
            />
          )),
        )}
      {moderation.mutedPeople.length > 0 &&
        group(
          'Muted people',
          moderation.mutedPeople.map((did) => (
            <PersonRow
              key={did}
              didDht={did}
              onHandleClick={onHandleClick}
              action={
                <button
                  type="button"
                  className={pill}
                  onClick={() => void unmute('mute-person', did)}
                >
                  Unmute
                </button>
              }
            />
          )),
        )}
      {moderation.mutedChannels.length > 0 &&
        group(
          'Muted channels',
          moderation.mutedChannels.map((channelID) => (
            <div
              key={channelID}
              className="flex items-center justify-between p-3 text-sm text-neutral-700"
            >
              <span className="truncate">
                {manifests[channelID]?.name ?? channelID}
              </span>
              <button
                type="button"
                className={pill}
                onClick={() => void unmute('mute-channel', channelID)}
              >
                Unmute
              </button>
            </div>
          )),
        )}
      {unblocking && (
        <UnblockNamed did={unblocking} onClose={() => setUnblocking(null)} />
      )}
    </section>
  )
}
