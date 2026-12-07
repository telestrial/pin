import { useEffect, useMemo, useState } from 'react'
import { type FeedChannel, type FeedEntry, portalKey } from '../../core/feed'
import { publishingEntries } from '../../core/publishing'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { useFeedStore } from '../../stores/feed'
import { postKey, usePendingStore } from '../../stores/pending'
import { usePinStore } from '../../stores/pin'
import {
  type PendingCommand,
  pendingProgress,
  read,
  readCollections,
} from '../api'
import { openDocs, subscribeDocChanges } from '../docs'

// The commands the Curator has accepted and not finished, kept current from it — the same
// shape as `useSettings`. A command made on another device of this identity arrives here
// as soon as its record syncs, so every device shows the same work in progress.

/** Read the Curator's pending commands into the store now, and again whenever the
 *  collection they live in moves. `onFinished` is called when a command this reader has
 *  known of is no longer pending — including one that was accepted and finished between
 *  two reads, which no answer ever showed: its record's change event is what names it.
 *  Returns what stops it. */
export function keepPendingCurrent(
  appKeyHex: string,
  onFinished?: () => void,
): () => void {
  let stopped = false
  let unsub: (() => void) | undefined
  // Every command id known to be or to have been pending and not yet seen finished: from
  // the answers shown, and from the change events on the collection (a record's key is
  // its id and `;`).
  const known = new Set<string>()

  const load = async () => {
    const ticket = usePendingStore.getState().begin()
    try {
      const answer = await read({ read: 'pending' })
      if (stopped) return
      if (answer.ok) {
        if (!usePendingStore.getState().applyRead(ticket, answer.ok)) return
        const now = new Set(answer.ok.map((c) => c.id))
        let finished = false
        for (const id of known) {
          if (!now.has(id)) {
            known.delete(id)
            finished = true
          }
        }
        for (const id of now) known.add(id)
        if (finished) onFinished?.()
        return
      }
      console.warn('pending: could not read:', answer.error.message)
    } catch (e) {
      // The last answer stands; the next change reads again.
      console.warn('pending: could not read:', e)
    }
  }

  void (async () => {
    await openDocs(appKeyHex)
    const watched = new Set(await readCollections({ read: 'pending' }))
    if (stopped) return
    unsub = subscribeDocChanges(({ collection, rkey }) => {
      if (!watched.has(collection)) return
      if (rkey.endsWith(';')) known.add(rkey.slice(0, -1))
      void load()
    })
    await load()
  })()

  return () => {
    stopped = true
    unsub?.()
  }
}

/** `keepPendingCurrent`, from the moment the doc is restored until the session ends. A
 *  pending record is restored with the rest of core, so reading before that would show an
 *  empty list that is only empty because the restore has not landed. */
export function usePending() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const connected = useAuthStore((s) => s.step === 'connected')
  const docRestored = useCuratorStore((s) => s.docRestore === 'ready')

  useEffect(() => {
    if (!connected || !storedKeyHex || !docRestored) return
    // Every command the Curator finishes may move bytes — an upload, a pin, a delete — so
    // the meter is read again whenever one finishes.
    return keepPendingCurrent(storedKeyHex, () => {
      void usePinStore.getState().refreshAccount()
    })
  }, [connected, storedKeyHex, docRestored])
}

/** What each pending repost or unrepost will make true, keyed by channel and then by
 *  `portalKey`: true to carry, false to drop. A repost menu shows it on the press, ahead of
 *  the commit — your own acts are instant for you. A newer press replaces an older one in
 *  the Curator, so there is one per pair. */
export function usePendingReposts(): ReadonlyMap<
  string,
  ReadonlyMap<string, boolean>
> {
  const commands = usePendingStore((s) => s.commands)
  return useMemo(() => {
    const out = new Map<string, Map<string, boolean>>()
    for (const c of commands) {
      if (c.verb !== 'repost' && c.verb !== 'unrepost') continue
      const inChannel = out.get(c.channelID) ?? new Map<string, boolean>()
      inChannel.set(portalKey(c.target), c.verb === 'repost')
      out.set(c.channelID, inChannel)
    }
    return out
  }, [commands])
}

/** The posts this identity is deleting, keyed by `postKey`. A feed leaves them out from
 *  the moment the delete is accepted, though the Curator takes seconds or longer to finish:
 *  your own acts are instant for you. */
export function useDeletingPosts(): ReadonlySet<string> {
  const commands = usePendingStore((s) => s.commands)
  return useMemo(
    () =>
      new Set(
        commands
          .filter((c) => c.verb === 'delete-post')
          .map((c) => postKey(c.channelID, c.publishedAt)),
      ),
    [commands],
  )
}

/** The files this identity is taking out of its posts, keyed by `removingKey`. A post shows
 *  without them from the press, as a deleted post leaves the feed. */
export function useRemovingFiles(): ReadonlySet<string> {
  const commands = usePendingStore((s) => s.commands)
  return useMemo(
    () =>
      new Set(
        commands.flatMap((c) =>
          c.verb === 'remove-file'
            ? [removingKey(c.channelID, c.publishedAt, c.url)]
            : [],
        ),
      ),
    [commands],
  )
}

/** A post's attachments less those being taken out of it. */
export function useShownAttachments<T extends { url: string }>(
  channelID: string,
  publishedAt: string,
  attachments: readonly T[] | undefined,
): T[] {
  const removing = useRemovingFiles()
  return (attachments ?? []).filter(
    (a) => !removing.has(removingKey(channelID, publishedAt, a.url)),
  )
}

function removingKey(channelID: string, publishedAt: string, url: string) {
  return `${postKey(channelID, publishedAt)}|${url}`
}

/** The comments this identity is posting on `on`, oldest first: shown in its thread from
 *  the press, until the record they become is written. */
export function usePostingComments(on: {
  channelID: string
  publishedAt: string
  comment?: { actor: string; createdAt: string }
}): Extract<PendingCommand, { verb: 'comment' }>[] {
  const commands = usePendingStore((s) => s.commands)
  return useMemo(
    () =>
      commands.flatMap((c) =>
        c.verb === 'comment' &&
        !c.cancelled &&
        c.on.channelID === on.channelID &&
        c.on.publishedAt === on.publishedAt &&
        c.on.comment?.actor === on.comment?.actor &&
        c.on.comment?.createdAt === on.comment?.createdAt
          ? [c]
          : [],
      ),
    [
      commands,
      on.channelID,
      on.publishedAt,
      on.comment?.actor,
      on.comment?.createdAt,
    ],
  )
}

/** Rows for the posts this identity is publishing, one per channel each goes to: on screen
 *  from the press, until the channel holds the post (`withPublishing` drops them then). */
export function usePublishing(): FeedEntry[] {
  const commands = usePendingStore((s) => s.commands)
  const myChannels = useAuthStore((s) => s.myChannels)
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const manifests = useFeedStore((s) => s.manifests)
  return useMemo(() => {
    const channels: Record<string, FeedChannel> = {}
    for (const c of myChannels) {
      channels[c.channelID] = {
        authorHandle: '',
        authorDidDht: myDidDht ?? undefined,
        channelID: c.channelID,
        name: c.name,
        avatar: manifests[c.channelID]?.avatar,
      }
    }
    return publishingEntries(
      // A cancelled publish leaves the feed at once, as a delete does.
      commands.flatMap((c) =>
        c.verb === 'publish-post' && !c.cancelled ? [c] : [],
      ),
      channels,
    )
  }, [commands, myChannels, myDidDht, manifests])
}

/** How often the sidebar asks how far an upload has got. Often enough that a bar moves
 *  smoothly at the ~3 MB/s a tab uploads at; asked only while something is uploading. */
export const PROGRESS_EVERY_MS = 500

/** Whether a command uploads bytes the person picked before it can finish: what lets it be
 *  cancelled, and what its progress is asked for. */
export function uploadsBytes(c: PendingCommand): boolean {
  return (
    c.verb === 'publish-post' ||
    c.verb === 'edit-post' ||
    c.verb === 'comment' ||
    c.verb === 'set-profile-images' ||
    c.verb === 'create-channel' ||
    c.verb === 'edit-channel' ||
    c.verb === 'save-to-library'
  )
}

/** How far each upload this device is running has got, by command id, asked of the
 *  Curator while any command is still uploading. Progress is memory only on the Curator's
 *  side, so it cannot arrive with the doc's changes the way the commands do. */
export function usePendingProgress(): Record<string, [number, number]> {
  const uploading = usePendingStore((s) =>
    s.commands.some(
      (c) => uploadsBytes(c) && 'uploaded' in c && !c.uploaded && !c.cancelled,
    ),
  )
  const [progress, setProgress] = useState<Record<string, [number, number]>>({})
  useEffect(() => {
    if (!uploading) {
      setProgress({})
      return
    }
    let stopped = false
    const ask = async () => {
      try {
        const now = await pendingProgress()
        if (!stopped) setProgress(now)
      } catch (e) {
        if (!stopped) console.warn('pending: could not read progress:', e)
      }
    }
    void ask()
    const timer = setInterval(() => void ask(), PROGRESS_EVERY_MS)
    return () => {
      stopped = true
      clearInterval(timer)
    }
  }, [uploading])
  return progress
}
