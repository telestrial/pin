import { create } from 'zustand'
import type { Conversation } from '../lib/channelConversations'
import type { Aggregate } from '../lib/channelTallies'

// What a page read of a channel this identity neither reads nor owns: the counts and the
// conversations its posts show, by subject, as the Curator's visit answered them.
//
// In memory only, and never written to the doc. A channel read or owned has its engagement
// kept in the doc by the Curator's loops; a channel only looked at has nothing keeping it
// there, and the pull loop deletes what it finds of one. So a page holds what it read for as
// long as the app is open, and the next visit reads again.

export type VisitedChannel = {
  /** Null when the visit could not read them, which says nothing about what was
   *  published. */
  tallies: Record<string, Aggregate> | null
  conversations: Record<string, Conversation> | null
}

type VisitedState = {
  channels: Record<string, VisitedChannel>
  put: (channelID: string, read: VisitedChannel) => void
}

export const useVisitedStore = create<VisitedState>((set) => ({
  channels: {},
  put: (channelID, read) =>
    set((s) => {
      // A read that could not reach one of them keeps what an earlier read found.
      const held = s.channels[channelID]
      return {
        channels: {
          ...s.channels,
          [channelID]: {
            tallies: read.tallies ?? held?.tallies ?? null,
            conversations: read.conversations ?? held?.conversations ?? null,
          },
        },
      }
    }),
}))

/** Hold what a visit read of `channelID` for the pages that show it. */
export function holdVisited(channelID: string, read: VisitedChannel): void {
  useVisitedStore.getState().put(channelID, {
    tallies: read.tallies,
    conversations: read.conversations,
  })
}

/** Call `onChange` whenever what a visit read of `channelID` changes. Returns the
 *  unsubscribe. */
export function watchVisited(
  channelID: string,
  onChange: () => void,
): () => void {
  return useVisitedStore.subscribe((s, prev) => {
    if (s.channels[channelID] !== prev.channels[channelID]) onChange()
  })
}
