// The Curator's API, from the client side.
//
// The Curator is the server and this app one of its clients. What the server accepts is
// defined once, in Rust (`pin_curator::api`); this module carries requests to it and
// answers back — over IPC to the native Curator on desktop, into the tab's own engine on
// the web — without knowing what any command does. The types below MIRROR the Rust ones
// field for field; a name is as load-bearing as its value.
//
// A command is what the person did: a verb, the ids of what it is about, and bytes only
// when the person supplied them. A read returns an assembled shape. Every answer is a value:
// an error comes back with a kind to act on, and only a transport that could not deliver
// the request rejects.

import {
  abandon_upload,
  curator_call,
  curator_read,
  curator_read_collections,
  stage_append,
  stage_begin,
  stage_discard,
  stage_end,
  upload_staged,
} from '../../crates/pin-core/pkg/pin_core.js'
import type { AttachmentRef, Facet } from '../core/types'
import { ensureWasm } from '../core/wasm'
import { inTauri } from './openExternal'

/** What the person did. Mirrors `pin_curator::api::Command`. */
export type Command =
  | { verb: 'mark-restored' }
  | { verb: 'watch'; author: string; channelKey: string }
  | { verb: 'unwatch'; channelID: string }
  | { verb: 'follow-channel'; author: string; channelID: string }
  | { verb: 'unfollow-channel'; channelID: string }
  | { verb: 'follow-person'; did: string }
  | { verb: 'unfollow-person'; did: string }
  | {
      verb: 'edit-profile'
      username?: string
      displayName?: string
      bio?: string
    }
  | { verb: 'set-theme'; theme: string }
  | { verb: 'set-show-on-profile'; channelID: string; on: boolean }
  | { verb: 'dismiss-invitation'; channelID: string; seatID: string }
  // INTERIM, until creating, editing and deleting a channel and setting profile images are
  // whole Curator commands: the frontend still does those flows and reports what it made.
  | {
      verb: 'record-own-channel'
      channelKey: string
      name: string
      visibility: 'public' | 'private' | 'secret'
      showOnProfile: boolean
    }
  | { verb: 'forget-own-channel'; channelID: string }
  | { verb: 'rename-own-channel'; channelID: string; name: string }
  | {
      verb: 'set-profile-images'
      avatarURL?: string
      coverURL?: string
      removeAvatar?: boolean
      removeCover?: boolean
    }
  /** Accepted at once and finished by the Curator's pending loop: read `pending` for how
   *  it is going. */
  | { verb: 'delete-post'; channelID: string; publishedAt: string }
  /** Accepted at once with the post's `publishedAt`; any staged files upload from the
   *  device that staged them, then each channel is committed to. */
  | {
      verb: 'publish-post'
      channelIDs: string[]
      body?: string
      facets?: Facet[]
      files?: PostFileName[]
    }
  /** Stop a publish that has not finished; the Curator gives back what it uploaded. A post
   *  that reached a channel first stays published. A delete cannot be cancelled. */
  | { verb: 'cancel'; commandID: string }

/** One of a new post's files as a command names it: staged on this device (`stage`), already
 *  in this identity's scope (a library item), or made by an upload on this device
 *  (`upload`), by its place in it. Mirrors `pin_curator::api::PostFileName`. */
export type PostFileName =
  | { from: 'staged'; stagedID: string; mimeType: string; filename?: string }
  | ({ from: 'held' } & AttachmentRef)
  | { from: 'uploaded'; uploadID: string; index: number }

/** One of a pending post's files, as its record holds it. Mirrors
 *  `pin_curator::pending::PostFile`. */
export type PostFile =
  | { from: 'staged'; stagedID: string; mimeType: string; filename?: string }
  | ({ from: 'held' } & AttachmentRef)
  | ({ from: 'uploaded' } & AttachmentRef)

/** What the client wants to know. Mirrors `pin_curator::api::Read`. */
export type Read = { read: 'settings' } | { read: 'pending' }

/** Mirrors `pin_curator::api::ErrorKind`. */
export type ErrorKind = 'invalid' | 'not-loaded' | 'not-found' | 'failed'

export type ApiError = { kind: ErrorKind; message: string }

/** An answer: what the request produced, or why not. */
export type Answer<T> =
  | { ok: T; error?: undefined }
  | { ok?: undefined; error: ApiError }

/** This identity's settings, assembled. Mirrors `pin_curator::settings::Settings`. */
export type Settings = {
  ownChannels: {
    channelID: string
    channelKey: string
    name: string
    createdAt: string
    visibility: string
    showOnProfile: boolean
  }[]
  watches: {
    channelID: string
    channelKey: string
    author: string
    at: string
  }[]
  followedChannels: { channelID: string; author: string; at: string }[]
  followedPeople: { did: string; at: string }[]
  profile: {
    username?: string
    displayName?: string
    bio?: string
    avatarURL?: string
    coverURL?: string
    updatedAt: string
  } | null
  preferences: { theme?: string }
  /** Each keyed by its channel, naming the seating it turned down. */
  dismissedInvitations: { channelID: string; seatID: string; at: string }[]
}

/** A command accepted and not yet finished, as the `pending` read answers it, oldest
 *  first. Mirrors `pin_curator::api::pending_view`: the command's own fields, its id, when
 *  it was accepted, and why its last attempt failed while it is failing. */
export type PendingCommand = (
  | { verb: 'delete-post'; channelID: string; publishedAt: string }
  | {
      verb: 'publish-post'
      channelIDs: string[]
      body: string
      facets?: Facet[]
      files?: PostFile[]
      publishedAt: string
      /** The staging store holding its files, while they are still to upload. */
      device?: string
      /** Whether its files and words are on Sia, so any device can finish it. */
      uploaded: boolean
    }
) & {
  id: string
  at: string
  lastError?: string
  /** Cancelled, and being given back. */
  cancelled?: boolean
}

/** What each read answers with. */
type ReadAnswers = { settings: Settings; pending: PendingCommand[] }

async function transport(
  command: 'curator_call' | 'curator_read' | 'curator_read_collections',
  request: string,
): Promise<string | string[]> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return invoke(command, { request })
  }
  await ensureWasm()
  if (command === 'curator_call') return curator_call(request)
  if (command === 'curator_read') return curator_read(request)
  return curator_read_collections(request)
}

/** Run a command. The id is minted here, so a resend of one request is one act. */
export async function call(
  command: Command,
  id: string = crypto.randomUUID(),
): Promise<Answer<unknown>> {
  const raw = (await transport(
    'curator_call',
    JSON.stringify({ id, command }),
  )) as string
  const { ok, error } = JSON.parse(raw) as { ok?: unknown; error?: ApiError }
  return error ? { error } : { ok }
}

/** A command the Curator refused, with the kind of refusal. */
export class CuratorError extends Error {
  readonly kind: ErrorKind
  constructor(kind: ErrorKind, message: string) {
    super(message)
    this.kind = kind
  }
}

/** Run a command and return what it answered, or throw a `CuratorError` saying why not. For
 *  a caller that has nothing to do about a refusal but report it. */
export async function command(command: Command): Promise<unknown> {
  const answer = await call(command)
  if (answer.error)
    throw new CuratorError(answer.error.kind, answer.error.message)
  return answer.ok
}

/** Answer a read. */
export async function read<R extends Read>(
  request: R,
): Promise<Answer<ReadAnswers[R['read']]>> {
  const raw = (await transport(
    'curator_read',
    JSON.stringify(request),
  )) as string
  return JSON.parse(raw) as Answer<ReadAnswers[R['read']]>
}

/** The collections a read depends on: read again when one of them changes. */
export async function readCollections(request: Read): Promise<string[]> {
  return (await transport(
    'curator_read_collections',
    JSON.stringify(request),
  )) as string[]
}

/** A file the Curator holds on this device, for a command to name. */
export type Staged = {
  stagedID: string
  /** Whether it outlives this process. False in a tab whose browser will not keep files
   *  (a private window), where it lasts only as long as the tab. */
  durable: boolean
  size: number
}

/** How much of a file crosses to the Curator at once: little enough that neither side
 *  holds much or freezes the page, much enough that the per-call cost vanishes. Measured
 *  2026-11-20 (CLAUDE.md, "Crossing the boundary"): no freeze at 1–16 MB on either side. */
export const STAGE_PIECE_BYTES = 4 * 1024 * 1024

/** Hand a file to the Curator, a piece at a time, so it never sits in memory whole on
 *  either side. Answers the staged file, or why it could not be staged. */
export async function stage(
  file: Blob,
  onWritten?: (bytes: number) => void,
): Promise<Answer<Staged>> {
  try {
    const native = inTauri()
    const invoke = native
      ? (await import('@tauri-apps/api/core')).invoke
      : undefined
    if (!native) await ensureWasm()
    const { stagedID, durable } = JSON.parse(
      invoke
        ? await invoke<string>('curator_stage_begin')
        : await stage_begin(),
    ) as { stagedID: string; durable: boolean }
    for (let at = 0; at < file.size; at += STAGE_PIECE_BYTES) {
      const piece = new Uint8Array(
        await file.slice(at, at + STAGE_PIECE_BYTES).arrayBuffer(),
      )
      const written = invoke
        ? await invoke<number>('curator_stage_append', piece, {
            headers: { 'pin-staged-id': stagedID },
          })
        : await stage_append(stagedID, piece)
      onWritten?.(written)
    }
    const size = invoke
      ? await invoke<number>('curator_stage_end', { stagedId: stagedID })
      : await stage_end(stagedID)
    return { ok: { stagedID, durable, size } }
  } catch (e) {
    return { error: { kind: 'failed', message: String(e) } }
  }
}

/** Let go of a staged file nothing will upload: a draft given up before its upload began. */
export async function discardStaged(stagedID: string): Promise<void> {
  try {
    if (inTauri()) {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('curator_stage_discard', { stagedId: stagedID })
      return
    }
    await ensureWasm()
    await stage_discard(stagedID)
  } catch (e) {
    // Swept once this process ends, which is the worst this costs.
    console.warn(`discard staged ${stagedID}:`, e)
  }
}

/** One staged file to upload. Mirrors `pin_curator::uploads::UploadFile`. */
export type UploadFile = {
  stagedID: string
  mimeType: string
  filename?: string
}

/** Upload staged files under `uploadID`, for `publish-post` to name as `uploaded`.
 *  `onProgress` hears shards sent against an ESTIMATE of how many there will be, so `sent`
 *  can pass `expected`. Answers the attachments, in order. The staged files are released
 *  either way. */
export async function upload(
  uploadID: string,
  files: UploadFile[],
  onProgress?: (sent: number, expected: number) => void,
): Promise<Answer<AttachmentRef[]>> {
  const request = JSON.stringify({ uploadID, files })
  try {
    let raw: string
    if (inTauri()) {
      const { invoke, Channel } = await import('@tauri-apps/api/core')
      const progress = new Channel<[number, number]>()
      progress.onmessage = ([sent, expected]) => onProgress?.(sent, expected)
      raw = await invoke<string>('curator_upload', {
        request,
        onProgress: progress,
      })
    } else {
      await ensureWasm()
      raw = await upload_staged(request, (sent: number, expected: number) =>
        onProgress?.(sent, expected),
      )
    }
    return { ok: JSON.parse(raw) as AttachmentRef[] }
  } catch (e) {
    return { error: { kind: 'failed', message: String(e) } }
  }
}

/** Give up on an upload: what it made is deleted, now if it has finished and when it lands
 *  if not. */
export async function abandonUpload(uploadID: string): Promise<void> {
  try {
    if (inTauri()) {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('curator_abandon_upload', { uploadId: uploadID })
      return
    }
    await ensureWasm()
    await abandon_upload(uploadID)
  } catch (e) {
    console.warn(`abandon upload ${uploadID}:`, e)
  }
}
