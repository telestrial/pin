import { Check } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type { AttachmentSource } from '../core/channels'
import {
  type AttachmentRef,
  type ItemRef,
  isValidAttachment,
  type OwnedChannel,
} from '../core/types'
import {
  abandonUpload,
  type Command,
  call,
  discardStaged,
  type PostFile,
  type PostFileName,
  stage,
  upload,
} from '../lib/api'
import { NOTE_CHAR_LIMIT } from '../lib/constants'
import { byteToChar, type DraftMention } from '../lib/facets'
import { useActionStore } from '../stores/actionQueue'
import { useAuthStore } from '../stores/auth'
import { useFeedStore } from '../stores/feed'
import { usePendingStore } from '../stores/pending'
import { useToastStore } from '../stores/toast'
import { kindForMime } from './AttachmentMedia'
import {
  type AttachmentDraft,
  Composer,
  type ComposerSubmission,
  newTempID,
} from './Composer'
import { ChannelAvatar } from './channel/ChannelAvatar'

// Writing a post. Everything about the form itself — the box, the mentions, attaching and
// previewing files, dragging onto it, the limit, the buttons — is `Composer`, shared with
// the comment composer. What is here is only what is true of a POST: which voice you are
// publishing as, editing one that already exists, and handing the bytes to a channel.
//
// A new post is a Curator command, made once its bytes are up: its picked files are handed
// to the Curator on this device and uploaded while the composer waits, showing how far
// along they are, and only then does `publish-post` name them. So the post exists only once
// its files do. An edit still goes through the frontend's journal.

/** A publish under way, for giving back what it got to if the composer goes away first. */
type PublishRun = {
  /** Staged files not yet handed to an upload. */
  staged: string[]
  /** An upload not yet named by a post. */
  uploadID?: string
  /** The composer has gone; stop where this is. */
  gone: boolean
}

/** `done` of `of` as a whole percentage, held under 100 until the work answers: an
 *  upload's count is an estimate and can pass it. */
function percent(done: number, of: number): string {
  return `${Math.min(99, Math.floor((done / Math.max(of, 1)) * 100))}%`
}

/** Give back what a run got to: its staged files, and its upload's objects. Safe to call
 *  more than once. */
function releaseRun(run: PublishRun) {
  for (const id of run.staged) void discardStaged(id)
  run.staged = []
  if (run.uploadID) void abandonUpload(run.uploadID)
  run.uploadID = undefined
}

/** Publish a new post: its picked files up first, then the command naming them. `report`
 *  hears how far along it is. Throws, keeping the draft, when a file will not go up or the
 *  post is refused; what it got to is given back either way. */
async function publishPost(
  channelID: string,
  submission: ComposerSubmission,
  run: PublishRun,
  report: (status: string) => void,
): Promise<void> {
  try {
    await publishPostRun(channelID, submission, run, report)
  } catch (e) {
    releaseRun(run)
    throw e
  }
}

async function publishPostRun(
  channelID: string,
  submission: ComposerSubmission,
  run: PublishRun,
  report: (status: string) => void,
): Promise<void> {
  const picked = submission.attachments.flatMap((a) =>
    a.source === 'file' ? [a] : [],
  )
  let made: AttachmentRef[] = []
  if (picked.length > 0) {
    // Handing the files over reads them off the disk; uploading them is the long part.
    const total = picked.reduce((n, a) => n + a.file.size, 0) || 1
    let before = 0
    const staged: { stagedID: string; mimeType: string; filename: string }[] =
      []
    for (const a of picked) {
      const answer = await stage(a.file, (written) =>
        report(`Preparing ${percent(before + written, total)}`),
      )
      if (answer.error)
        throw new Error(`${a.filename}: ${answer.error.message}`)
      run.staged.push(answer.ok.stagedID)
      if (run.gone) return
      before += a.file.size
      staged.push({
        stagedID: answer.ok.stagedID,
        mimeType: a.mimeType,
        filename: a.filename,
      })
    }
    report('Uploading 0%')
    const uploadID = crypto.randomUUID()
    // The upload releases the staged files itself, whichever way it goes.
    run.staged = []
    run.uploadID = uploadID
    const answer = await upload(uploadID, staged, (sent, expected) =>
      report(`Uploading ${percent(sent, expected)}`),
    )
    if (answer.error) {
      run.uploadID = undefined
      throw new Error(answer.error.message)
    }
    if (run.gone) return
    made = answer.ok
  }
  report('Publishing…')
  // Named for the command by their place in the upload; recorded, for the row shown at
  // once, as what the upload made.
  const files: PostFileName[] = []
  const recorded: PostFile[] = []
  let index = 0
  for (const a of submission.attachments) {
    if (a.source === 'url') {
      const held = {
        from: 'held' as const,
        url: a.url,
        mimeType: a.mimeType,
        filename: a.filename,
        byteSize: a.byteSize,
        contentHash: a.contentHash,
        objectID: a.objectID,
      }
      files.push(held)
      recorded.push(held)
      continue
    }
    if (!run.uploadID || !made[index])
      throw new Error(`${a.filename}: the upload did not answer for it`)
    files.push({ from: 'uploaded', uploadID: run.uploadID, index })
    recorded.push({ from: 'uploaded', ...made[index] })
    index++
  }
  const id = crypto.randomUUID()
  const command: Extract<Command, { verb: 'publish-post' }> = {
    verb: 'publish-post',
    channelIDs: [channelID],
    body: submission.body,
    ...(submission.facets.length > 0 ? { facets: submission.facets } : {}),
    ...(files.length > 0 ? { files } : {}),
  }
  const answer = await call(command, id)
  if (answer.error) throw new Error(answer.error.message)
  // The post names the upload now: nothing to give back.
  run.uploadID = undefined
  // On your screens on the press, ahead of the read that will say the same.
  const { publishedAt } = answer.ok as { publishedAt: string }
  const pending = usePendingStore.getState()
  if (!pending.commands.some((c) => c.id === id)) {
    pending.apply([
      ...pending.commands,
      {
        verb: 'publish-post',
        channelIDs: command.channelIDs,
        ...(command.facets ? { facets: command.facets } : {}),
        ...(recorded.length > 0 ? { files: recorded } : {}),
        body: submission.body,
        publishedAt,
        uploaded: false,
        id,
        at: publishedAt,
      },
    ])
  }
}

export type ComposeEditMode = {
  item: ItemRef
  channelID: string
  onCancel: () => void
}

export function Compose({
  channels,
  editing,
}: {
  channels: OwnedChannel[]
  editing?: ComposeEditMode
}) {
  const client = useAuthStore((s) => s.client)
  const enqueue = useActionStore((s) => s.enqueuePublish)
  const addToast = useToastStore((s) => s.addToast)
  const manifests = useFeedStore((s) => s.manifests)

  const [selectedID, setSelectedID] = useState(
    editing?.channelID ?? channels[0]?.channelID ?? '',
  )
  const [voiceOpen, setVoiceOpen] = useState(false)
  const voiceWrapperRef = useRef<HTMLDivElement | null>(null)
  // How far a publish has got, while one is under way.
  const [progress, setProgress] = useState<string | null>(null)
  const run = useRef<PublishRun | null>(null)

  // Leaving while files are going up abandons them: what was staged or uploaded is given
  // back, and the post is never made.
  useEffect(
    () => () => {
      const r = run.current
      if (!r) return
      r.gone = true
      releaseRun(r)
    },
    [],
  )

  const channel =
    channels.find((c) => c.channelID === selectedID) ?? channels[0]
  // Voice is locked when editing — the post is bound to its channel.
  const multiVoice = !editing && channels.length > 1

  useEffect(() => {
    if (!voiceOpen) return
    function onMouseDown(e: MouseEvent) {
      if (!voiceWrapperRef.current?.contains(e.target as Node)) {
        setVoiceOpen(false)
      }
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === 'Escape') setVoiceOpen(false)
    }
    document.addEventListener('mousedown', onMouseDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onMouseDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [voiceOpen])

  if (!channel) return null

  // The composer avatar is the selected channel's; authorHandle is just a mark-seed
  // fallback, empty now that there's no atproto handle.
  const handleForAvatar = ''

  async function handleSubmit(submission: ComposerSubmission) {
    // Thrown rather than returned, so the composer keeps the draft. Returning quietly would
    // clear a post that was never queued.
    if (!channel) throw new Error('No channel to publish to')
    if (!editing) {
      const r: PublishRun = { staged: [], gone: false }
      run.current = r
      try {
        await publishPost(channel.channelID, submission, r, (status) => {
          if (!r.gone) setProgress(status)
        })
      } catch (e) {
        if (!r.gone)
          addToast(`Couldn't publish: ${e instanceof Error ? e.message : e}`)
        throw e
      } finally {
        if (run.current === r) run.current = null
        if (!r.gone) setProgress(null)
      }
      return
    }
    if (!client) throw new Error('Not connected to Sia yet')
    // The journal keeps the bytes themselves, since a File would not survive the reload it
    // exists for.
    const attachmentSources: AttachmentSource[] = await Promise.all(
      submission.attachments.map(
        async (a): Promise<AttachmentSource> =>
          a.source === 'url'
            ? {
                kind: 'url',
                url: a.url,
                mimeType: a.mimeType,
                filename: a.filename,
                byteSize: a.byteSize,
                contentHash: a.contentHash,
                objectID: a.objectID,
              }
            : {
                kind: 'bytes',
                bytes: new Uint8Array(await a.file.arrayBuffer()),
                mimeType: a.mimeType,
                filename: a.filename,
              },
      ),
    )
    // sdk.upload rejects 0-byte uploads (verified day-0). For attachment-only posts, encode
    // a single space so the body object is valid; the renderer reads summary (which stays
    // as the empty trimmed string).
    const bodyBytes = submission.body
      ? new TextEncoder().encode(submission.body)
      : new Uint8Array([0x20])
    enqueue({
      payload: {
        type: 'text',
        title: '',
        summary: submission.body,
        mimeType: 'text/markdown',
        bytes: bodyBytes,
        attachmentSources:
          attachmentSources.length > 0 ? attachmentSources : undefined,
        facets: submission.facets.length > 0 ? submission.facets : undefined,
      },
      channelIDs: [channel.channelID],
      editingItemID: editing.item.id,
      removedAttachmentObjectIDs: submission.removedOriginalObjectIDs,
    })
    addToast('Queued for save')
    editing.onCancel()
  }

  return (
    <Composer
      avatar={
        <div ref={voiceWrapperRef} className="contents">
          {multiVoice ? (
            <button
              type="button"
              onClick={() => setVoiceOpen((v) => !v)}
              aria-label={`Voice: ${channel.name}. Change.`}
              aria-haspopup="menu"
              aria-expanded={voiceOpen}
              className="rounded-full focus:outline-none focus:ring-2 focus:ring-green-600 focus:ring-offset-1 cursor-pointer"
            >
              <ChannelAvatar
                channelID={channel.channelID}
                channelName={channel.name}
                authorHandle={handleForAvatar}
                avatar={manifests[channel.channelID]?.avatar}
                size="md"
              />
            </button>
          ) : (
            <ChannelAvatar
              channelID={channel.channelID}
              channelName={channel.name}
              authorHandle={handleForAvatar}
              avatar={manifests[channel.channelID]?.avatar}
              size="md"
            />
          )}

          {multiVoice && voiceOpen && (
            <div
              role="menu"
              aria-label="Choose voice"
              className="absolute top-full left-0 mt-1 z-20 min-w-50 bg-white border border-neutral-200 rounded-lg shadow-lg py-1"
            >
              {channels.map((c) => {
                const active = c.channelID === channel.channelID
                return (
                  <button
                    key={c.channelID}
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setSelectedID(c.channelID)
                      setVoiceOpen(false)
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 text-sm hover:bg-neutral-50 cursor-pointer"
                  >
                    <ChannelAvatar
                      channelID={c.channelID}
                      channelName={c.name}
                      authorHandle={handleForAvatar}
                      avatar={manifests[c.channelID]?.avatar}
                      size="sm"
                    />
                    <span className="flex-1 text-left text-neutral-900 truncate">
                      {c.name}
                    </span>
                    {active && (
                      <Check className="size-4 text-green-600" aria-hidden />
                    )}
                  </button>
                )
              })}
            </div>
          )}
        </div>
      }
      placeholder="What are you thinking about?"
      submitLabel={editing ? 'Save' : 'Publish'}
      busy={progress !== null}
      busyLabel={progress ?? undefined}
      limit={{ unit: 'chars', max: NOTE_CHAR_LIMIT }}
      onSubmit={handleSubmit}
      mentionTarget={{ channelID: channel.channelID }}
      onCancel={editing?.onCancel}
      startExpanded={!!editing}
      initialBody={editing?.item.summary ?? ''}
      initialAttachments={() => {
        if (!editing?.item.attachments) return []
        return editing.item.attachments
          .filter(isValidAttachment)
          .map((a): AttachmentDraft => {
            return {
              tempID: newTempID(),
              source: 'url',
              filename: a.filename ?? 'attachment',
              mimeType: a.mimeType,
              kind: kindForMime(a.mimeType),
              url: a.url,
              byteSize: a.byteSize,
              contentHash: a.contentHash,
              objectID: a.objectID,
              // Already published, so removing it is a removal that needs cleanup —
              // unlike an armed library item, whose bytes the library still references.
              // Legacy attachments lacking objectID can't be tracked; the orphan sweep
              // is the safety net.
              original: true,
            }
          })
      }}
      initialMentions={() => {
        const facets = editing?.item.facets
        const summary = editing?.item.summary ?? ''
        if (!facets) return []
        const out: DraftMention[] = []
        for (const f of facets) {
          const mf = f.features.find((x) => x.$type === 'pin.mention')
          if (!mf) continue
          const cs = byteToChar(summary, f.index.byteStart)
          const ce = byteToChar(summary, f.index.byteEnd)
          out.push({
            did: mf.did,
            handle: mf.handle ?? '',
            surface: summary.slice(cs, ce),
          })
        }
        return out
      }}
    />
  )
}
