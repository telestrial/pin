import { usePendingStore } from '../stores/pending'
import { useToastStore } from '../stores/toast'
import { call } from './api'

// Deleting one of your own posts, from wherever a post offers it: the pin on its row and
// the ⋯ menu beside it. One confirmation and one command, so the two cannot drift.

/** Ask, then delete. Resolves false when the person backed out. */
export async function confirmAndDeletePost(
  channelID: string,
  publishedAt: string,
): Promise<boolean> {
  const confirmation = window.prompt(
    'This removes the item from your channel and your storage. People who pinned it will keep their copies.\n\nType DELETE to confirm.',
  )
  if (confirmation !== 'DELETE') return false
  const addToast = useToastStore.getState().addToast
  try {
    await deletePost(channelID, publishedAt)
    addToast('Deleting post')
  } catch (err) {
    addToast(err instanceof Error ? err.message : 'Delete failed')
  }
  return true
}

/** Send `delete-post`. The Curator accepts it at once and finishes it in the background —
 *  out of the channel, reposts of it out of your other channels, your own endorsements
 *  withdrawn, the bytes nothing else holds freed (`pin_curator::pending`). */
export async function deletePost(
  channelID: string,
  publishedAt: string,
): Promise<void> {
  const id = crypto.randomUUID()
  const command = { verb: 'delete-post', channelID, publishedAt } as const
  const answer = await call(command, id)
  if (answer.error) throw new Error(answer.error.message)
  // Gone from your screens on the press, ahead of the read that will say the same.
  const pending = usePendingStore.getState()
  if (!pending.commands.some((c) => c.id === id)) {
    pending.apply([
      ...pending.commands,
      { ...command, id, at: new Date().toISOString() },
    ])
  }
}
