import { type FeedEntry, feedTimeOf } from './feed'
import { entryVerdict, type Moderation } from './moderation'

// What every list of posts does to its entries once they are collated.
//
// Collation decides WHAT a surface holds: `entriesForChannel` is the one rule for what a
// channel contributes, its own posts and the portals it circulates. This decides how a
// surface SHOWS what it holds — what it leaves out, in what order, and how many. It is one
// function because Home, a channel page and a profile are the same feed over different
// sources, and a rule written once per surface drifts into three answers nobody chose.
// Anything a surface does differently is an option here, named, so the difference is a
// decision someone can read rather than an accident of which file got edited.

export type FeedSortOrder = 'oldest' | 'newest'

export type FeedView = {
  order: FeedSortOrder
  /** Whether entries in a voice this identity muted or blocked are left out of the list.
   *
   *  TRUE for Home: a mute is about what reaches you, and Home is the surface things reach
   *  you on — a muted channel's posts and a muted person's are simply not there.
   *
   *  FALSE for a page you navigated to — a channel page, a profile. Going there is asking to
   *  see that voice, so its posts are shown even though it is muted, the way a mute on X
   *  quiets the timeline and leaves the person's own profile readable. The same holds for a
   *  block: a blocked person's posts still render on their own page, and the row offers no
   *  gestures on them (`EngagementRow` returns nothing for a blocked author), because a block
   *  ends engaging with them rather than pretending they published nothing.
   *
   *  Either way, something circulated BY somebody else stays in the list and the row stands
   *  in a placeholder for it (`FeedRow`): the person circulating it is not who was muted. */
  hideMuted: boolean
  /** How many to keep, newest-first by `order`'s clock before it is applied. Absent keeps
   *  everything. */
  limit?: number
  /** Posts of this identity's being deleted, by `postKey`. Left out of EVERY surface from
   *  the moment the delete is accepted — your own acts are instant for you — along with
   *  anything circulating them, since a portal's entry names the post it shows. Required,
   *  so no surface can forget it. */
  deleting: ReadonlySet<string>
}

/** How a post is named in `FeedView.deleting`: the canonical post identity. */
export function postKey(channelID: string, publishedAt: string): string {
  return `${channelID}:${publishedAt}`
}

/** The entries a list renders, in the order it renders them.
 *
 *  Sorted by `feedTimeOf`, so a circulated post lands when it was circulated rather than
 *  when it was written — otherwise something reposted today is buried wherever its original
 *  sits. A limit keeps the NEWEST whatever the order, then orders what it kept: a cap that
 *  trimmed by display order would show a profile frozen at its author's first posts when
 *  read oldest-first. */
export function viewFeed(
  entries: readonly FeedEntry[],
  moderation: Moderation | null,
  view: FeedView,
): FeedEntry[] {
  const kept = entries.filter(
    (e) =>
      !view.deleting.has(postKey(e.channel.channelID, e.item.publishedAt)) &&
      (!view.hideMuted || entryVerdict(e, moderation) !== 'hide'),
  )
  kept.sort((a, b) => feedTimeOf(b).localeCompare(feedTimeOf(a)))
  const capped = view.limit === undefined ? kept : kept.slice(0, view.limit)
  return view.order === 'oldest' ? capped.reverse() : capped
}
