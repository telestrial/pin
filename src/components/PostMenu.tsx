import type { FeedEntry } from '../core/feed'
import { copyLink } from '../lib/copyLink'
import { usePostLink } from '../lib/postLinks'
import { confirmAndDeletePost } from '../lib/posts'
import { useAuthStore } from '../stores/auth'
import { KeptOffTheRow, useModerationItems } from './ModerationMenu'
import { Menu, MenuItem, MenuSeparator, MoreButton } from './ui/Menu'

// The ⋯ on a post: what you can do with it besides the gestures under it.
//
// A link to it, on Public and Private channels (`usePostLink`). On your own post, edit and
// delete. Delete is also the pin on the row, which stays: a
// second, named way to the same act is an easy one to find (John, 2026-11-20). On anybody
// else's, muting its channel and muting or blocking its author — the same items as the ⋯
// on their channel page, so a post you want gone can be dealt with where you met it.

export function PostMenu({
  entry,
  onEdit,
}: {
  entry: FeedEntry
  /** Opening the editor for this post. Absent where the surface has nowhere to edit. */
  onEdit?: (entry: FeedEntry) => void
}) {
  const { item, channel } = entry
  const own = useAuthStore((s) =>
    s.myChannels.some((c) => c.channelID === channel.channelID),
  )
  const link = usePostLink(channel.channelID, {
    publishedAt: item.publishedAt,
  })
  const copy = link && (
    <MenuItem onSelect={() => void copyLink(link)}>Copy link</MenuItem>
  )
  const { items: moderation, dialogs } = useModerationItems({
    did: own ? '' : (channel.authorDidDht ?? ''),
    channel: { channelID: channel.channelID, name: channel.name },
  })

  if (own) {
    // Edit goes through the post composer, which writes text posts only.
    const editable = !!onEdit && item.type === 'text'
    return (
      <Menu trigger={(props) => <MoreButton {...props} />}>
        {copy}
        {editable && (
          <MenuItem onSelect={() => onEdit(entry)}>Edit post</MenuItem>
        )}
        <MenuItem
          danger
          onSelect={() =>
            void confirmAndDeletePost(channel.channelID, item.publishedAt)
          }
        >
          Delete post
        </MenuItem>
      </Menu>
    )
  }

  // Somebody with no did:dht cannot be muted or blocked by one.
  const others = channel.authorDidDht ? moderation : null
  if (!copy && !others) return null
  return (
    <>
      <Menu trigger={(props) => <MoreButton {...props} />}>
        {copy}
        {copy && others && <MenuSeparator />}
        {others}
      </Menu>
      <KeptOffTheRow>{dialogs}</KeptOffTheRow>
    </>
  )
}
