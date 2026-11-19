// Every channel this identity follows or watches and does not own, as the lists of them
// show it.
//
// A follow and a watch are separate settings entries — a follow brings no watch with it —
// so a list of either alone misses the other. The name is the channel's own, from the
// manifest the feed holds for anything read; settings carry no copy of it, and the id
// stands in until one arrives.

import { useMemo } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'

export type FollowingRow = {
  channelID: string
  /** The channel's author, a did:dht. */
  author: string
  name: string
  watched: boolean
  followed: boolean
}

/** Watches newest first, then channels followed and not watched. A follow carries no
 *  time, so those keep the order the Curator answered in. */
export function useFollowing(): FollowingRow[] {
  const myChannels = useAuthStore((s) => s.myChannels)
  const subscriptions = useAuthStore((s) => s.subscriptions)
  const follows = useAuthStore((s) => s.follows)
  const manifests = useFeedStore((s) => s.manifests)

  return useMemo(() => {
    const owned = new Set(myChannels.map((c) => c.channelID))
    const followed = new Set(follows.map((f) => f.channelID))
    const watches = subscriptions
      .filter((s) => !owned.has(s.channelID))
      .sort((a, b) => b.addedAt.localeCompare(a.addedAt))
    const watched = new Set(watches.map((s) => s.channelID))
    const name = (channelID: string) => manifests[channelID]?.name || channelID
    return [
      ...watches.map((s) => ({
        channelID: s.channelID,
        author: s.didDht ?? '',
        name: name(s.channelID),
        watched: true,
        followed: followed.has(s.channelID),
      })),
      ...follows
        .filter((f) => !watched.has(f.channelID) && !owned.has(f.channelID))
        .map((f) => ({
          channelID: f.channelID,
          author: f.didDht,
          name: name(f.channelID),
          watched: false,
          followed: true,
        })),
    ]
  }, [myChannels, subscriptions, follows, manifests])
}
