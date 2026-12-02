// Every channel this identity follows or watches and does not own, as the lists of them
// show it.
//
// A follow and a watch are separate settings entries — a follow brings no watch with it —
// so a list of either alone misses the other. The name is the channel's own, from the
// manifest the feed holds for anything read; settings carry no copy of it.
//
// A channel the feed holds no manifest for — not yet read, or no longer read because its
// author's directory stopped listing it — is named from its sighting, the record the
// Curator keeps of any channel it has read. That sighting also says when the channel was
// judged gone, which is the only place that verdict lives for a followed channel that left
// the read set. The id stands in when neither is held.

import { useEffect, useMemo, useState } from 'react'
import { sighting_collection } from '../../../crates/pin-core/pkg/pin_core.js'
import { ensureWasm } from '../../core/wasm'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'
import { subscribeDocChanges } from '../docs'
import { type ChannelSighting, readChannelSighting } from '../sightings'
import type { GoneWhy } from '../visit'

export type FollowingRow = {
  channelID: string
  /** The channel's author, a did:dht. */
  author: string
  name: string
  watched: boolean
  followed: boolean
  /** Why the channel's sighting judged it gone, for a channel the feed does not read. */
  gone?: GoneWhy
}

/** Watches newest first, then channels followed and not watched. A follow carries no
 *  time, so those keep the order the Curator answered in. */
export function useFollowing(): FollowingRow[] {
  const myChannels = useAuthStore((s) => s.myChannels)
  const subscriptions = useAuthStore((s) => s.subscriptions)
  const follows = useAuthStore((s) => s.follows)
  const appKeyHex = useAuthStore((s) => s.storedKeyHex)
  const manifests = useFeedStore((s) => s.manifests)

  const rows = useMemo(() => {
    const owned = new Set(myChannels.map((c) => c.channelID))
    const followed = new Set(follows.map((f) => f.channelID))
    const watches = subscriptions
      .filter((s) => !owned.has(s.channelID))
      .sort((a, b) => b.addedAt.localeCompare(a.addedAt))
    const watched = new Set(watches.map((s) => s.channelID))
    return [
      ...watches.map((s) => ({
        channelID: s.channelID,
        author: s.didDht ?? '',
        watched: true,
        followed: followed.has(s.channelID),
      })),
      ...follows
        .filter((f) => !watched.has(f.channelID) && !owned.has(f.channelID))
        .map((f) => ({
          channelID: f.channelID,
          author: f.didDht,
          watched: false,
          followed: true,
        })),
    ]
  }, [myChannels, subscriptions, follows])

  // Sightings only for the rows the feed cannot name.
  const unnamed = useMemo(
    () =>
      rows
        .filter((r) => !manifests[r.channelID])
        .map((r) => r.channelID)
        .sort()
        .join(','),
    [rows, manifests],
  )
  const sightings = useSightings(appKeyHex, unnamed)

  return useMemo(
    () =>
      rows.map((r) => {
        const manifest = manifests[r.channelID]
        if (manifest) return { ...r, name: manifest.name || r.channelID }
        const sighting = sightings[r.channelID]
        return {
          ...r,
          name: sighting?.name || r.channelID,
          ...(sighting?.gone && { gone: sighting.gone.why }),
        }
      }),
    [rows, manifests, sightings],
  )
}

/** The sightings held for a comma-joined list of channel ids, read again when the Curator
 *  writes any sighting. */
function useSightings(
  appKeyHex: string | null,
  joined: string,
): Record<string, ChannelSighting> {
  const [sightings, setSightings] = useState<Record<string, ChannelSighting>>(
    {},
  )

  useEffect(() => {
    const ids = joined ? joined.split(',') : []
    if (!appKeyHex || ids.length === 0) {
      setSightings({})
      return
    }
    let cancelled = false
    const read = async () => {
      const held = await Promise.all(
        ids.map(async (id) => [id, await readChannelSighting(appKeyHex, id)]),
      )
      if (cancelled) return
      setSightings(
        Object.fromEntries(
          held.filter((e): e is [string, ChannelSighting] => e[1] !== null),
        ),
      )
    }
    void read()
    let stop = () => {}
    void ensureWasm().then(() => {
      if (cancelled) return
      const collection = sighting_collection()
      stop = subscribeDocChanges((change) => {
        if (change.collection === collection) void read()
      })
    })
    return () => {
      cancelled = true
      stop()
    }
  }, [appKeyHex, joined])

  return sightings
}
