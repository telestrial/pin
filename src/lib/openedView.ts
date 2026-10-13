import type { View } from '../components/Home'
import type { FeedEntry } from '../core/feed'

/** Where opening a feed row goes.
 *
 *  A circulated COMMENT opens the comment, not the post it was made under — what the row
 *  showed is the remark, and opening a row has to land on the thing the row was.
 *
 *  The comment is SPREAD rather than copied field by field: a copy drops whatever the type
 *  gains after it was written, which is how a comment once arrived here without its facets
 *  and rendered every mention in it as plain text. */
export function opened(entry: FeedEntry, returnTo: View): View {
  if (!entry.comment) return { kind: 'reading', entry, returnTo }
  return {
    kind: 'reading-comment',
    // A feed entry carries only what a row needs; a comment page shows the whole record, so
    // the parts a row never used are filled in as absent rather than guessed at.
    comment: { kind: 'comment', subject: '', version: '', ...entry.comment },
    post: {
      channelID: entry.channel.channelID,
      publishedAt: entry.item.publishedAt,
    },
    channel: entry.channel,
    returnTo,
  }
}
