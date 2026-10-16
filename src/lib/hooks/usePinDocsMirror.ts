import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useModerationStore } from '../../stores/moderation'
import { usePinStore } from '../../stores/pin'
import { isRemoteChange, openDocs, subscribeDocChanges } from '../docs'
import {
  drainPendingReleases,
  collection as pinnedCollection,
  pinRkey,
  readPinRecords,
  syncPinRecords,
} from '../pinRecords'

// Your library, kept in step with the doc.
//
// The WRITING is done where the deciding is: `pinStore.pin` records a pin as it makes
// it, and `unpin` releases the record as it drops it. That is the whole reason this
// file is small — an action knows exactly what it did, where something watching a list
// change afterwards has to work it out, and can't ever be sure whether an absence is a
// release or a pin another device made that hasn't reached it yet.
//
// What's left is the two things an action can't do for itself.
//
// CATCH-UP. A doc write that failed leaves a pin held locally but not travelling, and a
// device that pinned while offline has a whole list in that state. So on boot, and
// whenever the doc says something moved, anything missing is written. Additive only:
// this never deletes, because from here an absence is unreadable. Failed releases are
// retried separately, from the record the unpin left behind.
//
// READ. Applies the doc's records back into the store, gated on our own state being
// fully recorded — a local pin we haven't pushed must not be overwritten by a doc that
// hasn't heard about it. When local IS recorded the doc wins, deletions included, which
// is how another device's unpin reaches this one.

// The public half of the same gesture: every pin should also have a signed endorsement,
// so it can be counted. Additive, like the pin catch-up and for the identical reason —
// a record this pass doesn't recognize belongs to another device, and deleting it would
// be deletion by absence.
//
// It also UPGRADES: a pin made before its channel's manifest had loaded was endorsed
// without a reference, and this fills one in once the manifest is there. That works
// without re-signing because the reference sits outside the signature.
async function catchUpEndorsements(appKeyHex: string): Promise<void> {
  const { endorsedItemFor } = await import('../../stores/pin')
  const { syncEndorsements } = await import('../engagement')
  const { settleWithdrawals } = await import('../withdrawn')
  const { useFeedStore } = await import('../../stores/feed')
  const manifests = useFeedStore.getState().manifests
  // Nothing until the block list is read: an endorsement written before it would put this
  // identity's pin back on something by a person it blocked. Run again when it lands.
  const moderation = useModerationStore.getState().moderation
  if (!moderation) return

  await settleWithdrawals()
  const wanted = usePinStore.getState().pinned.flatMap((p) => {
    const item = endorsedItemFor(p)
    if (!item) return []
    const manifest = manifests[item.channelID]
    // Kept, and not counted: a block withdraws this identity's pin on their things, and an
    // unblock is what brings it back, by this same pass finding it no longer blocked.
    const author = item.comment?.actor ?? manifest?.authorDidDht
    if (author && author in moderation.blocked) return []
    const referenceAuthor =
      manifest?.visibility === 'public' && manifest.authorDidDht
        ? manifest.authorDidDht
        : null
    return [{ kind: 'pin' as const, item, referenceAuthor }]
  })
  await syncEndorsements(appKeyHex, wanted)
}

export function usePinDocsMirror() {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)

  useEffect(() => {
    if (!storedKeyHex) return
    let cancelled = false
    let busy = false
    // The rkeys we've confirmed are recorded. `local === recorded` is the clean-state
    // test the read side gates on; null until the first catch-up, which is exactly the
    // state where an unpushed pin and one the doc never held look the same.
    let recorded: string | null = null
    // The pin collection's name, from Rust. Until it resolves the change filter lets
    // everything through, which costs a guarded no-op at worst.
    let collName: string | null = null
    void pinnedCollection().then((c) => {
      collName = c
    })
    // Set while the store is being updated FROM the doc, so a change we caused doesn't
    // read as one to catch up on.
    let applying = false

    const localFingerprint = async () => {
      const keys = await Promise.all(
        usePinStore.getState().pinned.map((p) => pinRkey(p)),
      )
      return keys.sort().join('\n')
    }

    const catchUp = async () => {
      if (busy) return
      busy = true
      try {
        await drainPendingReleases(storedKeyHex)
        await syncPinRecords(storedKeyHex, usePinStore.getState().pinned)
        if (cancelled) return
        recorded = await localFingerprint()
        // The endorsement half of the same gesture, from the same list and on the same
        // trigger — so it rides here rather than mounting a second hook that would
        // subscribe to the doc again to learn the same thing. After the pin records, and
        // outside what `recorded` gates: the read side's clean-state test is about pins,
        // and an endorsement that hasn't travelled must not hold a pin back.
        await catchUpEndorsements(storedKeyHex)
      } catch (e) {
        // Leaves `recorded` as it was, so the read side stays out of the way until
        // this device's own pins have travelled.
        console.warn('pin catch-up failed (will retry):', e)
      } finally {
        busy = false
      }
    }

    const applyRecords = async () => {
      if (applying) return
      applying = true
      try {
        if (recorded === null || (await localFingerprint()) !== recorded) return
        const fromDoc = await readPinRecords(storedKeyHex)
        if (cancelled) return
        const next = [...fromDoc].sort((a, b) =>
          a.pinnedAt.localeCompare(b.pinnedAt),
        )
        const keys = next.map((p) => `${p.objectID}:${p.item.itemURL}`).join()
        const current = usePinStore
          .getState()
          .pinned.map((p) => `${p.objectID}:${p.item.itemURL}`)
          .join()
        if (keys === current) return
        usePinStore.getState().adoptPinned(next)
        recorded = await localFingerprint()
      } catch {
        // Transient (engine mid-open, a record mid-download) — the next change
        // announces itself and this runs again.
      } finally {
        applying = false
      }
    }

    let unsubChanges: (() => void) | null = null

    // Driven by the doc's change feed. `isRemoteChange` filters our own writes, which
    // would bounce straight back; an empty collection is a stream-level event (content
    // finishing its download) and counts.
    //
    // Attached only once the doc is open. On desktop the feed is served by the
    // Curator's engine, and attaching before it exists fails silently for the whole
    // session — leaving this hook reading only on mount, so a peer's pin would appear
    // on the next launch and never while running.
    const watch = async () => {
      await openDocs(storedKeyHex)
      if (cancelled) return
      unsubChanges = subscribeDocChanges(({ collection, kind }) => {
        if (!isRemoteChange(kind)) return
        if (collection && collName && collection !== collName) return
        void applyRecords()
      })
    }

    // A local change means there may be something to catch up on — a record whose write
    // failed, most often. Cheap when there isn't: syncPinRecords skips records that
    // already say what they should.
    const unsubStore = usePinStore.subscribe((s, p) => {
      if (s.pinned === p.pinned || applying) return
      void catchUp()
    })
    // A block made or lifted changes which pins are endorsed, and the list arriving at boot
    // is what lets the endorsement half run at all.
    const unsubModeration = useModerationStore.subscribe((s, p) => {
      if (s.moderation !== p.moderation) void catchUp()
    })

    // Boot: get this device's pins recorded, then read back whatever else the doc has.
    // Push for speed, pull for truth — a pin made elsewhere while this instance was
    // closed has no event left to catch.
    void (async () => {
      await catchUp()
      if (cancelled) return
      // Watch before the read, so a change landing between the two isn't missed.
      await watch()
      if (!cancelled) void applyRecords()
    })()

    return () => {
      cancelled = true
      unsubModeration()
      unsubChanges?.()
      unsubStore()
    }
  }, [storedKeyHex])
}
