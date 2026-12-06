import type { PublishedComment } from '../../lib/channelConversations'
import { commentIDOf, withdrawComment } from '../../lib/comments'
import type { EndorsedItem } from '../../lib/engagement'
import { useAuthStore } from '../../stores/auth'
import { useToastStore } from '../../stores/toast'
import { KeptOffTheRow, useModerationItems } from '../ModerationMenu'
import { Menu, MenuItem, MoreButton } from '../ui/Menu'

// The ⋯ on a comment: on your own, taking it back; on anybody else's, muting or blocking
// whoever wrote it. A comment is written by a person and sits in no channel of theirs, so
// there is no channel to mute here.

export function CommentMenu({
  comment,
  on,
  onRemoved,
}: {
  comment: PublishedComment
  /** What the comment was said on: the post, or the comment it replies to. Taking a comment
   *  back names it, so where this is not known there is no Remove. */
  on?: EndorsedItem
  /** After taking it back, for a page that showed only this comment. */
  onRemoved?: () => void
}) {
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const own = !!myDidDht && comment.actor === myDidDht
  const { items: moderation, dialogs } = useModerationItems({
    did: own ? '' : comment.actor,
  })

  if (own) {
    if (!on || !storedKeyHex) return null
    async function remove() {
      if (!on || !storedKeyHex) return
      if (!window.confirm('Remove this comment?')) return
      try {
        await withdrawComment(storedKeyHex, on, await commentIDOf(comment))
        onRemoved?.()
      } catch (e) {
        useToastStore
          .getState()
          .addToast(e instanceof Error ? e.message : 'Remove failed')
      }
    }
    return (
      <Menu trigger={(props) => <MoreButton {...props} />}>
        <MenuItem danger onSelect={() => void remove()}>
          Remove comment
        </MenuItem>
      </Menu>
    )
  }

  if (!moderation) return null
  return (
    <>
      <Menu trigger={(props) => <MoreButton {...props} />}>{moderation}</Menu>
      <KeptOffTheRow>{dialogs}</KeptOffTheRow>
    </>
  )
}
