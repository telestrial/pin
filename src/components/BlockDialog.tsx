import { useEffect, useState } from 'react'
import { isMembersOnly } from '../core/channels'
import type { LeftChannel, Undo } from '../core/moderation'
import { undoFor } from '../lib/blockUndo'
import { useModeration } from '../lib/hooks/useModeration'
import { invitePerson, NoEncryptionKey } from '../lib/invite'
import { readRoster, standingMembers } from '../lib/members'
import { useActionStore } from '../stores/actionQueue'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { useToastStore } from '../stores/toast'
import { RequestButton } from './RequestButton'
import { Modal } from './ui/Modal'

// Blocking somebody, and lifting it.
//
// A block takes away this identity's own relations with them — follows, likes, reposts —
// and keeps a record of what it took, so an unblock can put it back. Two things it can do
// that cannot simply be undone are asked about first, per channel, ticked by default:
// removing them from your members-only channels re-keys each one, and leaving theirs is a
// withdrawal they act on. Lifting the block offers both back rather than doing either.

/** One channel a block can act on, and whether it will. */
type Choice = { channelID: string; name: string; ticked: boolean }

function Checks({
  heading,
  choices,
  onToggle,
}: {
  heading: string
  choices: Choice[]
  onToggle: (channelID: string) => void
}) {
  if (choices.length === 0) return null
  return (
    <fieldset className="space-y-1.5 pt-3">
      <legend className="text-xs font-medium text-neutral-500">
        {heading}
      </legend>
      {choices.map((c) => (
        <label
          key={c.channelID}
          className="flex items-center gap-2 text-sm text-neutral-700"
        >
          <input
            type="checkbox"
            checked={c.ticked}
            onChange={() => onToggle(c.channelID)}
          />
          {c.name}
        </label>
      ))}
    </fieldset>
  )
}

const toggle = (channelID: string) => (choices: Choice[]) =>
  choices.map((c) =>
    c.channelID === channelID ? { ...c, ticked: !c.ticked } : c,
  )

export function BlockDialog({
  did,
  name,
  onClose,
}: {
  did: string
  name: string
  onClose: () => void
}) {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const myChannels = useAuthStore((s) => s.myChannels)
  const subscriptions = useAuthStore((s) => s.subscriptions)
  const manifests = useFeedStore((s) => s.manifests)
  const enqueueBlock = useActionStore((s) => s.enqueueBlock)
  const [mine, setMine] = useState<Choice[]>([])
  const [busy, setBusy] = useState(false)

  // Your members-only channels they hold a standing seat in. Read from each roster, since
  // nothing else says who is in.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      const found: Choice[] = []
      for (const c of myChannels) {
        if (!isMembersOnly(c.visibility)) continue
        const seats = await readRoster(c.channelID).catch(() => [])
        if (standingMembers(seats).some((s) => s.did === did))
          found.push({ channelID: c.channelID, name: c.name, ticked: true })
      }
      if (!cancelled) setMine(found)
    })()
    return () => {
      cancelled = true
    }
  }, [myChannels, did])

  // Their members-only channels you are in: the ones you watch, by them.
  const [theirs, setTheirs] = useState<(Choice & LeftChannel)[]>(() =>
    subscriptions
      .filter(
        (s) =>
          s.didDht === did && isMembersOnly(manifests[s.channelID]?.visibility),
      )
      .map((s) => ({
        channelID: s.channelID,
        channelKey: s.channelKey,
        didDht: did,
        name: manifests[s.channelID]?.name ?? s.cachedName ?? s.channelID,
        ticked: true,
      })),
  )

  async function confirm() {
    if (!storedKeyHex) return
    setBusy(true)
    try {
      const undo: Undo = await undoFor(storedKeyHex, did, {
        members: mine.filter((c) => c.ticked).map((c) => c.channelID),
        left: theirs
          .filter((c) => c.ticked)
          .map(({ channelID, channelKey, didDht, name }) => ({
            channelID,
            channelKey,
            didDht,
            name,
          })),
      })
      enqueueBlock({ did, name, at: new Date().toISOString(), undo })
      onClose()
    } finally {
      setBusy(false)
    }
  }

  return (
    <Modal onClose={onClose} labelledBy="block-title" describedBy="block-desc">
      <h2 id="block-title" className="text-base font-semibold text-neutral-900">
        Block @{name}?
      </h2>
      <p id="block-desc" className="text-sm text-neutral-600 pt-2">
        You stop following them, your likes and reposts of their things come
        down, and nothing they do reaches you or counts on what you publish.
        Unblocking puts your side back.
      </p>
      <Checks
        heading="Remove them from your channels"
        choices={mine}
        onToggle={(id) => setMine(toggle(id))}
      />
      <Checks
        heading="Leave their channels"
        choices={theirs}
        onToggle={(id) =>
          setTheirs((t) => toggle(id)(t) as (Choice & LeftChannel)[])
        }
      />
      <div className="flex justify-end gap-2 pt-4">
        <button
          type="button"
          onClick={onClose}
          className="px-3 py-1.5 text-xs font-medium text-neutral-600 hover:bg-neutral-100 rounded-md cursor-pointer"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={() => void confirm()}
          disabled={busy}
          className="px-3 py-1.5 text-xs font-medium text-white bg-neutral-900 hover:bg-neutral-700 rounded-md cursor-pointer disabled:opacity-50"
        >
          {busy ? 'Blocking…' : 'Block'}
        </button>
      </div>
    </Modal>
  )
}

function InviteBack({ channelID, did }: { channelID: string; did: string }) {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const channel = useAuthStore((s) =>
    s.myChannels.find((c) => c.channelID === channelID),
  )
  const addToast = useToastStore((s) => s.addToast)
  const [state, setState] = useState<'idle' | 'busy' | 'done'>('idle')
  if (!channel) return null
  return (
    <div className="flex items-center justify-between gap-3 text-sm text-neutral-700">
      <span>{channel.name}</span>
      <button
        type="button"
        disabled={state !== 'idle' || !storedKeyHex}
        onClick={() => {
          if (!storedKeyHex) return
          setState('busy')
          invitePerson(storedKeyHex, channel.channelKey, did)
            .then(() => setState('done'))
            .catch((e) => {
              setState('idle')
              addToast(
                e instanceof NoEncryptionKey
                  ? e.message
                  : `Couldn’t invite: ${String(e)}`,
              )
            })
        }}
        className="px-2.5 py-1 text-xs font-medium text-neutral-700 bg-neutral-100 hover:bg-neutral-200 rounded-full cursor-pointer disabled:opacity-50"
      >
        {state === 'done'
          ? 'Invited'
          : state === 'busy'
            ? 'Inviting…'
            : 'Invite back'}
      </button>
    </div>
  )
}

export function UnblockDialog({
  did,
  name,
  onClose,
}: {
  did: string
  name: string
  onClose: () => void
}) {
  const enqueueUnblock = useActionStore((s) => s.enqueueUnblock)
  const block = useModeration()?.blocked[did]
  const [lifted, setLifted] = useState<Undo | null>(null)

  function confirm() {
    // A block whose record has not reached this instance yet lifts with nothing to put
    // back here; the instance that made it holds the rest.
    const undo: Undo = block?.undo ?? {
      person: false,
      follows: [],
      likes: [],
      reposts: [],
      members: [],
      left: [],
    }
    enqueueUnblock({ did, name, undo })
    if (undo.members.length === 0 && undo.left.length === 0) onClose()
    else setLifted(undo)
  }

  return (
    <Modal onClose={onClose} labelledBy="unblock-title">
      <h2
        id="unblock-title"
        className="text-base font-semibold text-neutral-900"
      >
        {lifted ? `Unblocked @${name}` : `Unblock @${name}?`}
      </h2>
      {!lifted ? (
        <>
          <p className="text-sm text-neutral-600 pt-2">
            Your follows, likes and reposts of theirs come back as they were.
          </p>
          <div className="flex justify-end gap-2 pt-4">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 text-xs font-medium text-neutral-600 hover:bg-neutral-100 rounded-md cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={confirm}
              className="px-3 py-1.5 text-xs font-medium text-white bg-neutral-900 hover:bg-neutral-700 rounded-md cursor-pointer"
            >
              Unblock
            </button>
          </div>
        </>
      ) : (
        <div className="space-y-3 pt-2">
          {lifted.members.length > 0 && (
            <div className="space-y-1.5">
              <p className="text-xs font-medium text-neutral-500">
                They were removed from these. Inviting them back is up to you.
              </p>
              {lifted.members.map((channelID) => (
                <InviteBack key={channelID} channelID={channelID} did={did} />
              ))}
            </div>
          )}
          {lifted.left.length > 0 && (
            <div className="space-y-1.5">
              <p className="text-xs font-medium text-neutral-500">
                You left these. Getting back in is theirs to approve.
              </p>
              {lifted.left.map((c) => (
                <div
                  key={c.channelID}
                  className="flex items-center justify-between gap-3 text-sm text-neutral-700"
                >
                  <span>{c.name}</span>
                  <RequestButton
                    channelID={c.channelID}
                    channelKey={c.channelKey}
                    author={c.didDht}
                    channelName={c.name}
                  />
                </div>
              ))}
            </div>
          )}
          <div className="flex justify-end pt-2">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 text-xs font-medium text-white bg-neutral-900 hover:bg-neutral-700 rounded-md cursor-pointer"
            >
              Done
            </button>
          </div>
        </div>
      )}
    </Modal>
  )
}
