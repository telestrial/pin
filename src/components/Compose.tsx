import { Check } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import {
  type ItemRef,
  isValidAttachment,
  type OwnedChannel,
} from '../core/types'
import { type Command, call, type PostFile, stage } from '../lib/api'
import { NOTE_CHAR_LIMIT } from '../lib/constants'
import { byteToChar, type DraftMention } from '../lib/facets'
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
// A post and an edit are both Curator commands: picked files are handed to the Curator on
// this device (staged), then `publish-post` or `edit-post` names them, and the Curator
// uploads and commits in the background — the sidebar's In flight shows how far along. A
// new post joins the feed once its files are up; an edited one shows its old version until
// the new one is committed. The composer waits only for the handing over.

/** `done` of `of` as a whole percentage, held under 100 until the work answers. */
function percent(done: number, of: number): string {
  return `${Math.min(99, Math.floor((done / Math.max(of, 1)) * 100))}%`
}

/** Hand a submission's picked files to the Curator, naming the ones already on Sia as
 *  held. `report` hears how far it has got. Throws when a file cannot be staged. */
async function stageFiles(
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

/** The words, mentions and files every post command carries. */
function postFields(submission: ComposerSubmission, files: PostFile[]) {
  return {
    body: submission.body,
    ...(submission.facets.length > 0 ? { facets: submission.facets } : {}),
    ...(files.length > 0 ? { files } : {}),
  }
}

/** Publish a new post as a Curator command. Throws, keeping the draft, when it is refused
 *  or a file cannot be staged. */
async function publishPost(
  channelID: string,
  submission: ComposerSubmission,
  report: (status: string) => void,
): Promise<void> {
  const files = await stageFiles(submission, report)
  const id = crypto.randomUUID()
  const command: Extract<Command, { verb: 'publish-post' }> = {
    verb: 'publish-post',
    channelIDs: [channelID],
    ...postFields(submission, files),
  }
  const answer = await call(command, id)
  if (answer.error) throw new Error(answer.error.message)
  // On your screens on the press, ahead of the read that will say the same.
  const { publishedAt } = answer.ok as { publishedAt: string }
  const pending = usePendingStore.getState()
  if (!pending.commands.some((c) => c.id === id)) {
    pending.apply([
      ...pending.commands,
      {
        ...command,
        body: submission.body,
        publishedAt,
        uploaded: false,
        id,
        at: publishedAt,
      },
    ])
  }
}

/** Replace a post with what the composer now holds, as a Curator command. Throws, keeping
 *  the draft, when it is refused or a file cannot be staged. */
async function editPost(
  item: ItemRef,
  channelID: string,
  submission: ComposerSubmission,
  report: (status: string) => void,
): Promise<void> {
  const files = await stageFiles(submission, report)
  const answer = await call({
    verb: 'edit-post',
    channelID,
    publishedAt: item.publishedAt,
    ...postFields(submission, files),
  })
  if (answer.error) throw new Error(answer.error.message)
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
  const addToast = useToastStore((s) => s.addToast)
  const manifests = useFeedStore((s) => s.manifests)

  const [selectedID, setSelectedID] = useState(
    editing?.channelID ?? channels[0]?.channelID ?? '',
  )
  const [voiceOpen, setVoiceOpen] = useState(false)
  const voiceWrapperRef = useRef<HTMLDivElement | null>(null)
  // How far the handing over of a new post's files has got, while it is under way.
  const [progress, setProgress] = useState<string | null>(null)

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
    // clear a post that was never sent.
    if (!channel) throw new Error('No channel to publish to')
    try {
      if (editing) {
        await editPost(editing.item, channel.channelID, submission, setProgress)
      } else {
        await publishPost(channel.channelID, submission, setProgress)
      }
    } catch (e) {
      const what = editing ? 'save' : 'publish'
      addToast(`Couldn't ${what}: ${e instanceof Error ? e.message : e}`)
      throw e
    } finally {
      setProgress(null)
    }
    editing?.onCancel()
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
