// A post or comment page opened from a channel this identity does not read.
//
// The page is a view of its channel, so the Curator visits the channel: reads it and records
// the sighting, which is where the comment gate learns whether the channel takes comments and
// where the people it names are kept to be read later. A channel this identity reads or owns
// is held already, and is not visited.
//
// A feed entry carries no channel key, deliberately, so K comes from what the crawl recorded
// of the channel's author — read first by visiting them when nothing is recorded, which
// records them as looked at too. A channel its author does not advertise has no K to find
// here and is not visited; nothing can be written on it from this page either.

import { useEffect } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'
import { holdVisited } from '../../stores/visited'
import { readDirectory } from '../directories'
import { visitChannel, visitPerson } from '../visit'

export function useChannelVisit(
  channelID: string | undefined,
  author: string | undefined,
): void {
  const appKeyHex = useAuthStore((s) => s.storedKeyHex)
  const held = useFeedStore((s) =>
    channelID ? s.manifests[channelID] !== undefined : false,
  )
  const owned = useAuthStore((s) =>
    s.myChannels.some((c) => c.channelID === channelID),
  )

  useEffect(() => {
    if (!appKeyHex || !channelID || !author || held || owned) return
    let cancelled = false
    void (async () => {
      const advertised = (record: Awaited<ReturnType<typeof readDirectory>>) =>
        record?.channels.find((c) => c.channelID === channelID)?.key
      let key = advertised(await readDirectory(appKeyHex, author))
      if (!key) {
        const read = await visitPerson(appKeyHex, author)
        if (read.kind === 'read') key = advertised(read.record)
      }
      if (!key || cancelled) return
      const visit = await visitChannel(appKeyHex, key, author)
      if (visit.kind === 'read') holdVisited(channelID, visit)
    })().catch((e) => console.warn('could not visit the channel:', e))
    return () => {
      cancelled = true
    }
  }, [appKeyHex, channelID, author, held, owned])
}
