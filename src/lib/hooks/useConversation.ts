// Reading one post's conversation from a screen.
//
// Its own hook rather than a field on `useEngagement`, for the reason the two live in
// separate records: a feed row wants the count and nothing else, and mounting this per row
// would have every row in a feed reading every comment body in it. A post that has been
// OPENED is where the words are wanted.
//
// Reads the cache the Curator writes and re-reads when it moves, exactly as a count does.
// Both rungs land at one address, so nothing here knows whether what it is reading arrived
// by live sync from the author or off Sia through the floor.

import { useEffect, useState } from 'react'
import { useAuthStore } from '../../stores/auth'
import { useCuratorStore } from '../../stores/curator'
import { watchVisited } from '../../stores/visited'
import {
  type Conversation,
  readConversation,
  threadSubject,
  withOwnComments,
} from '../channelConversations'
import { ownCommentsOn } from '../comments'
import { subscribeDocChanges } from '../docs'
import type { EndorsedItem } from '../engagement'

/** The collection a conversation is cached in. Named here only to filter the change feed;
 *  the addresses themselves come from Rust. */
const THREAD = 'thread'
/** Where this identity's own comments are, shown before their host publishes them. */
const COMMENT = 'comment'

export function useConversation(item: EndorsedItem): Conversation | null {
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const myDidDht = useAuthStore((s) => s.myDidDht)
  // Holding no record of an own comment means it was taken back only once the doc's own
  // records are restored.
  const restored = useCuratorStore((s) => s.docRestore === 'ready')
  const me = restored ? (myDidDht ?? null) : null
  const [conversation, setConversation] = useState<Conversation | null>(null)

  // Destructured so the effect depends on the item's identity rather than on the object,
  // which callers rebuild every render.
  //
  // A COMMENT'S PAIR IS PART OF THAT IDENTITY. Rebuilding the target without it made a
  // comment's thread read its POST's conversation — replies to one remark showing as
  // replies to the post. Spread as primitives, because the deps array compares by reference
  // and a caller rebuilds the object every render.
  const { channelID, publishedAt, attachment } = item
  const commentActor = item.comment?.actor
  const commentCreatedAt = item.comment?.createdAt
  // A withheld comment's address, the one thing a placeholder publishes of it. Carried
  // through the rebuild for the same reason as the pair above: dropping it read the POST's
  // conversation as the placeholder's replies.
  const withheld = item.withheld

  useEffect(() => {
    if (!storedKeyHex) return
    let cancelled = false

    const refresh = async () => {
      const target: EndorsedItem = {
        channelID,
        publishedAt,
        attachment,
        comment:
          commentActor && commentCreatedAt
            ? { actor: commentActor, createdAt: commentCreatedAt }
            : undefined,
        withheld,
      }
      const [held, own] = await Promise.all([
        readConversation(storedKeyHex, target),
        threadSubject(target)
          .then(ownCommentsOn)
          .catch((e) => {
            console.warn('could not read your own comments:', e)
            return []
          }),
      ])
      if (!cancelled) setConversation(withOwnComments(held, own, me))
    }

    // Subscribed BEFORE the first read, and only once the doc is open — both halves for the
    // reasons `useEngagement` gives: subscribing to an engine that isn't up fails silently,
    // and reading first would drop a write that landed in between.
    let unsub = () => {}
    // And what a visit read, for a channel only looked at.
    const unwatch = watchVisited(channelID, () => void refresh())
    void (async () => {
      try {
        unsub = subscribeDocChanges(({ collection }) => {
          if (collection && collection !== THREAD && collection !== COMMENT)
            return
          void refresh()
        })
      } catch (e) {
        // No stream: the mount read below still shows what is cached, and the next mount
        // tries again.
        console.warn('could not watch for conversation changes:', e)
      }
      if (!cancelled) void refresh()
    })()

    return () => {
      cancelled = true
      unsub()
      unwatch()
    }
  }, [
    storedKeyHex,
    me,
    channelID,
    publishedAt,
    attachment,
    commentActor,
    commentCreatedAt,
    withheld,
  ])

  return conversation
}
