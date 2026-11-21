// A post being published, on screen before its channel holds it.
//
// Publishing is a Curator command: accepted at once with the post's `publishedAt`, then
// uploaded and committed in the background (`pin_curator::pending`). A post with files
// becomes a row only once they are up — until then it is the sidebar's, with its progress
// — so a post is never on screen without its files. One with none is a row from the press.
// The row is marked as publishing until the channel's manifest holds it. Pure, so every
// list of posts takes it the same way.

import type { FeedChannel, FeedEntry } from './feed'
import type { AttachmentRef, Facet } from './types'

/** A pending publish, as much of it as a row needs. Structural, so core stays clear of
 *  the client layer (`lib/api`'s `PendingCommand`). */
export type Publishing = {
  id: string
  channelIDs: string[]
  body: string
  facets?: Facet[]
  files?: ({ from: 'staged' } | ({ from: 'held' } & AttachmentRef))[]
  publishedAt: string
  /** Whether its files and words are on Sia. */
  uploaded: boolean
  /** Its files once uploaded, in order: the ones picked and the ones it named. */
  attachments?: AttachmentRef[]
}

/** One row per channel a publish goes to, among `channels`, for each publish with no file
 *  still to upload. */
export function publishingEntries(
  publishes: readonly Publishing[],
  channels: Readonly<Record<string, FeedChannel>>,
): FeedEntry[] {
  return publishes.flatMap((p) => {
    const files = p.files ?? []
    if (!p.uploaded && files.some((f) => f.from === 'staged')) return []
    const held =
      p.attachments ??
      files.flatMap((f) =>
        f.from === 'held'
          ? [attachment(f as { from: 'held' } & AttachmentRef)]
          : [],
      )
    return p.channelIDs.flatMap((channelID) => {
      const channel = channels[channelID]
      if (!channel) return []
      return [
        {
          item: {
            id: `publishing:${p.id}`,
            itemURL: '',
            type: 'text' as const,
            title: '',
            summary: p.body,
            publishedAt: p.publishedAt,
            mimeType: 'text/markdown',
            byteSize: 0,
            ...(held.length > 0 ? { attachments: held } : {}),
            ...(p.facets?.length ? { facets: p.facets } : {}),
          },
          channel,
          publishing: true,
        },
      ]
    })
  })
}

function attachment({
  from: _,
  ...ref
}: { from: 'held' } & AttachmentRef): AttachmentRef {
  return ref
}

/** `entries` with the publishing rows whose channel does not hold the post yet. */
export function withPublishing(
  entries: readonly FeedEntry[],
  publishing: readonly FeedEntry[],
): FeedEntry[] {
  const held = new Set(
    entries
      .filter((e) => !e.repost)
      .map((e) => `${e.channel.channelID} ${e.item.publishedAt}`),
  )
  return [
    ...entries,
    ...publishing.filter(
      (p) => !held.has(`${p.channel.channelID} ${p.item.publishedAt}`),
    ),
  ]
}
