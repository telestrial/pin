import type { ComposerSubmission } from '../components/Composer'
import { type PostFile, stage } from './api'

// Handing a composer's picked files to the Curator on this device, for a post, an edit or a
// comment to name. A file already on Sia (an armed library item) is named as held.

/** `done` of `of` as a whole percentage, held under 100 until the work answers. */
function percent(done: number, of: number): string {
  return `${Math.min(99, Math.floor((done / Math.max(of, 1)) * 100))}%`
}

/** Hand a submission's picked files to the Curator, naming the ones already on Sia as
 *  held. `report` hears how far it has got. Throws when a file cannot be staged. */
export async function stageFiles(
  submission: ComposerSubmission,
  report: (status: string) => void,
): Promise<PostFile[]> {
  const total =
    submission.attachments.reduce(
      (n, a) => n + (a.source === 'file' ? a.file.size : 0),
      0,
    ) || 1
  let before = 0
  const files: PostFile[] = []
  for (const a of submission.attachments) {
    if (a.source === 'url') {
      files.push({
        from: 'held',
        url: a.url,
        mimeType: a.mimeType,
        filename: a.filename,
        byteSize: a.byteSize,
        contentHash: a.contentHash,
        objectID: a.objectID,
      })
      continue
    }
    const staged = await stage(a.file, (written) =>
      report(`Preparing ${percent(before + written, total)}`),
    )
    before += a.file.size
    if (staged.error) throw new Error(`${a.filename}: ${staged.error.message}`)
    files.push({
      from: 'staged',
      stagedID: staged.ok.stagedID,
      mimeType: a.mimeType,
      filename: a.filename,
    })
  }
  return files
}
