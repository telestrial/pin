import { useState } from 'react'
import { copyLink } from '../lib/copyLink'
import { useIdentityName } from '../lib/hooks/useIdentityName'
import { useModeration } from '../lib/hooks/useModeration'
import { setModeration } from '../lib/moderation'
import { useAuthStore } from '../stores/auth'
import { useToastStore } from '../stores/toast'
import { BlockDialog, UnblockDialog } from './BlockDialog'
import { Menu, MenuItem, MenuSeparator, MoreButton } from './ui/Menu'

// Muting and blocking, from wherever a person or one of their channels is shown.
//
// A mute is private and takes effect at once, so it is a plain toggle. A block takes
// things away and asks first, which is the dialog's job. On a channel page the channel
// can be muted on its own — one voice of theirs rather than everything they do — and the
// person behind it muted or blocked as a whole.

type Whom = {
  /** The person, by did:dht. */
  did: string
  /** What to call them, when the caller already knows; looked up otherwise. */
  name?: string
  /** The channel being shown, when this is on a channel page. */
  channel?: { channelID: string; name: string }
}

/** The mute and block items for a person (and the channel shown, if any), and the dialogs
 *  a block or unblock opens. The dialogs go outside the menu, since a menu takes its items
 *  away as it closes. `items` is null until the lists are read. */
export function useModerationItems({ did, name: given, channel }: Whom) {
  const looked = useIdentityName(given ? '' : did)
  const name = given ?? looked
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const addToast = useToastStore((s) => s.addToast)
  const moderation = useModeration()
  const [dialog, setDialog] = useState<'block' | 'unblock' | null>(null)

  // Nothing is offered until the lists are read: a toggle shown before then would say the
  // wrong thing about somebody already muted or blocked.
  if (!moderation) return { items: null, dialogs: null }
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

  return {
    items: (
      <>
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
      </>
    ),
    dialogs: (
      <>
        {dialog === 'block' && (
          <BlockDialog did={did} name={name} onClose={() => setDialog(null)} />
        )}
        {dialog === 'unblock' && (
          <UnblockDialog
            did={did}
            name={name}
            onClose={() => setDialog(null)}
          />
        )}
      </>
    ),
  }
}

/** Around the dialogs a block or unblock opens, where the menu sits in a row that opens
 *  something when clicked. The dialog is a portal, but React still bubbles its clicks and
 *  keys up the component tree, into the row. */
export function KeptOffTheRow({ children }: { children: React.ReactNode }) {
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: stops events, does nothing itself
    <span
      className="contents"
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {children}
    </span>
  )
}

/** The ⋯ on somebody else's channel page or profile. `link` adds Copy link above the
 *  moderation items — left out by the caller where copying one would hand on a read the
 *  page's owner did not give (a Secret channel). */
export function ModerationMenu({ link, ...whom }: Whom & { link?: string }) {
  const { items, dialogs } = useModerationItems(whom)
  if (!items) return null
  return (
    <>
      <Menu trigger={(props) => <MoreButton {...props} />}>
        {link && (
          <>
            <MenuItem onSelect={() => void copyLink(link)}>Copy link</MenuItem>
            <MenuSeparator />
          </>
        )}
        {items}
      </Menu>
      {dialogs}
    </>
  )
}
