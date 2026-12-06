import { useToastStore } from '../stores/toast'

/** Put a Pin link on the clipboard and say so. */
export async function copyLink(url: string): Promise<void> {
  const addToast = useToastStore.getState().addToast
  try {
    await navigator.clipboard.writeText(url)
    addToast('Link copied')
  } catch {
    addToast('Couldn’t copy the link')
  }
}
