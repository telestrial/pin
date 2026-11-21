// A post being published, on screen before its channel holds it.
//
// Publishing is a Curator command: accepted at once with the post's `publishedAt`, then
// uploaded and committed in the background (`pin_curator::pending`). Your own acts are
// instant for you, so the post is a row from the press — built from the pending record,
// with the words and any files already on Sia, and marked as publishing until the channel's
// manifest holds it. Pure, so every list of posts takes it the same way.

import type { FeedChannel, FeedEntry } from './feed'
import type { AttachmentRef, Facet } from './types'

/** A pending publish, as much of it as a row needs. Structural, so core stays clear of
 *  the client layer (`lib/api`'s `PendingCommand`). */
export type Publishing = {
  id: string
  channelIDs: string[]
  body: string
  facets?: Facet[]
  files?: (
    | { from: 'staged' }
    | ({ from: 'held' | 'uploaded' } & AttachmentRef)
  )[]
  publishedAt: string
}

/** One row per channel a publish goes to, among `channels`. A file already on Sia — held,
 *  or uploaded before the post was made — is shown; one still to upload has no address yet,
 *  so it is counted rather than shown. */
export function publishingEntries(
  publishes: readonly Publishing[],
  channels: Readonly<Record<string, FeedChannel>>,
): FeedEntry[] {
  return publishes.flatMap((p) => {
    const files = p.files ?? []
    const held = files.flatMap((f) =>
      f.from === 'staged' ? [] : [attachment(f)],
    )
    const uploading = files.length - held.length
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
          publishing: { uploading },
        },
      ]
    })
  })
}

function attachment({
  from: _,
  ...ref
}: { from: 'held' | 'uploaded' } & AttachmentRef): AttachmentRef {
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
