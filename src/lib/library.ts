import { usePendingStore } from '../stores/pending'
import { call, type PendingCommand, stage } from './api'

// Saving a file to the library: handed to the Curator on this device, then a command naming
// it. The Curator uploads it and records it as a library pin (`pin_curator::pending`).

/** Stage `file` and ask the Curator to keep it in the library; the save shows in flight at
 *  once. Throws when the file cannot be staged or the command is refused. */
export async function saveToLibrary(file: File): Promise<void> {
  const staged = await stage(file)
  if (staged.error) throw new Error(`${file.name}: ${staged.error.message}`)
  const mimeType = file.type || 'application/octet-stream'
  const id = crypto.randomUUID()
  const answer = await call(
    {
      verb: 'save-to-library',
      stagedID: staged.ok.stagedID,
      mimeType,
      filename: file.name,
    },
    id,
  )
  if (answer.error) throw new Error(answer.error.message)
  const pending = usePendingStore.getState()
  if (pending.commands.some((c) => c.id === id)) return
  const at = new Date().toISOString()
  const shown: PendingCommand = {
    verb: 'save-to-library',
    file: {
      from: 'staged',
      stagedID: staged.ok.stagedID,
      mimeType,
      filename: file.name,
    },
    savedAt: at,
    uploaded: false,
    id,
    at,
  }
  pending.apply([...pending.commands, shown])
}
