import { copyLink } from '../../lib/copyLink'
import { Menu, MenuItem, MoreButton } from '../ui/Menu'

// The ⋯ on your own channel page: editing it, its link, and deleting it. Delete is also
// the pin beside it, which stays — a second, named way to the same act (as on a post).

export function OwnChannelMenu({
  link,
  onEdit,
  onDelete,
}: {
  /** The channel's link, once this identity's did is known. */
  link: string | null
  onEdit?: () => void
  onDelete?: () => void
}) {
  if (!link && !onEdit && !onDelete) return null
  return (
    <Menu trigger={(props) => <MoreButton {...props} />}>
      {onEdit && <MenuItem onSelect={onEdit}>Edit channel</MenuItem>}
      {link && (
        <MenuItem onSelect={() => void copyLink(link)}>Copy link</MenuItem>
      )}
      {onDelete && (
        <MenuItem danger onSelect={onDelete}>
          Delete channel
        </MenuItem>
      )}
    </Menu>
  )
}
