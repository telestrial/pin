import { MoreHorizontal } from 'lucide-react'
import { useState } from 'react'
import { useIdentityName } from '../lib/hooks/useIdentityName'
import { useModeration } from '../lib/hooks/useModeration'
import { setModeration } from '../lib/moderation'
import { useAuthStore } from '../stores/auth'
import { useToastStore } from '../stores/toast'
import { BlockDialog, UnblockDialog } from './BlockDialog'
import { Menu, MenuItem } from './ui/Menu'

// Muting and blocking, from wherever a person or one of their channels is shown.
//
// A mute is private and takes effect at once, so it is a plain toggle. A block takes
// things away and asks first, which is the dialog's job. On a channel page the channel
// can be muted on its own — one voice of theirs rather than everything they do — and the
// person behind it muted or blocked as a whole.

export function ModerationMenu({
  did,
  name: given,
  channel,
}: {
  /** The person, by did:dht. */
  did: string
  /** What to call them, when the caller already knows; looked up otherwise. */
  name?: string
  /** The channel being shown, when this is on a channel page. */
  channel?: { channelID: string; name: string }
}) {
  const looked = useIdentityName(given ? '' : did)
  const name = given ?? looked
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const addToast = useToastStore((s) => s.addToast)
  const moderation = useModeration()
  const [dialog, setDialog] = useState<'block' | 'unblock' | null>(null)

  // Nothing is offered until the lists are read: a toggle shown before then would say the
  // wrong thing about somebody already muted or blocked.
  if (!moderation) return null
  const blocked = did in moderation.blocked
  const mutedPerson = moderation.mutedPeople.includes(did)
  const mutedChannel =
    !!channel && moderation.mutedChannels.includes(channel.channelID)

  async function mute(
    list: 'mute-person' | 'mute-channel',
    id: string,
    on: boolean,
    label: string,
  ) {
    if (!storedKeyHex) return
    try {
      await setModeration(storedKeyHex, list, id, on)
      addToast(on ? `Muted ${label}` : `Unmuted ${label}`)
    } catch (e) {
      addToast(`Couldn’t ${on ? 'mute' : 'unmute'}: ${String(e)}`)
    }
  }

  return (
    <>
      <Menu
        trigger={(props) => (
          <button
            type="button"
            {...props}
            aria-label="More"
            className="p-1.5 text-neutral-500 hover:text-neutral-900 hover:bg-neutral-100 rounded-md transition-colors cursor-pointer"
          >
            <MoreHorizontal className="size-4" />
          </button>
        )}
      >
        {channel && (
          <MenuItem
            onSelect={() =>
              void mute(
                'mute-channel',
                channel.channelID,
                !mutedChannel,
                `“${channel.name}”`,
              )
            }
          >
            {mutedChannel ? 'Unmute this channel' : 'Mute this channel'}
          </MenuItem>
        )}
        {!blocked && (
          <MenuItem
            onSelect={() =>
              void mute('mute-person', did, !mutedPerson, `@${name}`)
            }
          >
            {mutedPerson ? `Unmute @${name}` : `Mute @${name}`}
          </MenuItem>
        )}
        <MenuItem
          danger={!blocked}
          onSelect={() => setDialog(blocked ? 'unblock' : 'block')}
        >
          {blocked ? `Unblock @${name}` : `Block @${name}`}
        </MenuItem>
      </Menu>

      {dialog === 'block' && (
        <BlockDialog did={did} name={name} onClose={() => setDialog(null)} />
      )}
      {dialog === 'unblock' && (
        <UnblockDialog did={did} name={name} onClose={() => setDialog(null)} />
      )}
    </>
  )
}
