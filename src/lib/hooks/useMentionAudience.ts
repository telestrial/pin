import { useEffect, useState } from 'react'
import { channelKeyFromBase64 } from '../../core/crypto'
import { useAuthStore } from '../../stores/auth'
import { useFeedStore } from '../../stores/feed'
import { readChannels } from '../../stores/reading'
import { readConversation } from '../channelConversations'
import { auditFollowers } from '../channelLocatorNative'
import { readRoster, standingMembers } from '../members'

// Who may be mentioned in what is being written, on a channel that is not public.
//
// A mention of somebody outside a members-only channel either leaks it or goes nowhere —
// delivery refuses to point an outsider at a post or a comment there — so the picker offers
// only people inside it. Who that is depends on who is writing:
//
//   - the channel's author knows everyone: the roster's standing members;
//   - a member sees the others through the follower list the author publishes for members
//     to check: the author, that list, and whoever has spoken in the conversation.
//
// Private and Secret alike — a follow on either is visible to every member, and the two
// differ in being advertised, not in what a member can see (John, 2026-10-13). A channel
// whose author has published no follower list yet offers its author and its speakers.
//
// A channel whose visibility is not known is treated as not public, the direction a comment's
// seal takes for the same reason: offering too few is a picker that is quiet, offering too
// many is a mention that leaks.

/** What is being written into: a channel, and for a comment the post it is under. */
export type MentionTarget = { channelID: string; publishedAt?: string }

/** `null` while anyone may be mentioned; otherwise the only people who may. */
export function useMentionAudience(target?: MentionTarget): Set<string> | null {
  const channelID = target?.channelID
  const publishedAt = target?.publishedAt
  const own = useAuthStore((s) =>
    s.myChannels.find((c) => c.channelID === channelID),
  )
  const manifest = useFeedStore((s) =>
    channelID ? s.manifests[channelID] : undefined,
  )
  const visibility = own ? own.visibility : manifest?.visibility
  const open = !channelID || visibility === 'public'
  const author = manifest?.authorDidDht
  const [audience, setAudience] = useState<Set<string> | null>(null)

  useEffect(() => {
    if (open || !channelID) {
      setAudience(null)
      return
    }
    // Restricted from the first render, before anything is read: an empty picker for a
    // moment, never an open one.
    setAudience(new Set())
    let cancelled = false
    void (async () => {
      const { storedKeyHex: appKeyHex, myDidDht } = useAuthStore.getState()
      const people = new Set<string>()
      if (own) {
        for (const seat of standingMembers(await readRoster(channelID))) {
          people.add(seat.did)
        }
      } else {
        if (author) people.add(author)
        if (appKeyHex && publishedAt) {
          const held = await readConversation(appKeyHex, {
            channelID,
            publishedAt,
          })
          for (const c of held?.comments ?? []) people.add(c.actor)
        }
        const key = readChannels().find(
          (c) => c.channelID === channelID,
        )?.channelKey
        if (
          (visibility === 'private' || visibility === 'secret') &&
          author &&
          key
        ) {
          const audit = await auditFollowers(
            channelKeyFromBase64(key),
            author,
            myDidDht ?? undefined,
          ).catch(() => null)
          const followers = audit
            ? ((JSON.parse(audit) as { followers?: string[] }).followers ?? [])
            : []
          for (const did of followers) people.add(did)
        }
      }
      if (myDidDht) people.delete(myDidDht)
      if (!cancelled) setAudience(people)
    })().catch(() => {
      // Whatever was not read stays out, which is the side to fail on.
    })
    return () => {
      cancelled = true
    }
  }, [open, channelID, publishedAt, own, author, visibility])

  return audience
}
