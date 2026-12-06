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
  curator_call,
  curator_read,
  curator_read_collections,
  pending_progress,
  stage_append,
  stage_begin,
  stage_end,
} from '../../crates/pin-core/pkg/pin_core.js'

import type { Moderation } from '../core/moderation'
import type { AccountSnapshot } from '../core/pin'
import type { PinnedObjectInfo } from '../core/siaClient'
import type { AttachmentRef, Facet } from '../core/types'
import { ensureWasm } from '../core/wasm'
import type { PinnedItemRef } from '../stores/pin'
import type { JoinRequest, MyRequestRecords } from './access'
import type { CommentAttachment, CommentFacet } from './comments'
import type { Membership, Seat } from './members'
import { inTauri } from './openExternal'
import type { PortalTarget } from './repost'
import type { ChannelVisit, Visit } from './visit'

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
  /** Create a channel. Accepted at once with its `channelID`; its images upload from the
   *  device that staged them, then the Curator commits its manifest and records it as owned,
   *  watched and (unless secret) followed. Cancellable until the manifest is committed. */
  | {
      verb: 'create-channel'
      name: string
      description?: string
      visibility: 'public' | 'private' | 'secret'
      showOnProfile: boolean
      avatar?: ImagePick
      cover?: ImagePick
    }
  /** Change one of this identity's channels; a field left out is not touched. Accepted at
   *  once; its images upload from the device that staged them, then the Curator commits the
   *  edited manifest (after any earlier edit of the same channel), renames it and frees the
   *  images it replaces. Cancellable until the commit. */
  | {
      verb: 'edit-channel'
      channelID: string
      name?: string
      description?: string
      comments?: boolean
      avatar?: ChannelImageChange
      cover?: ChannelImageChange
    }
  /** Accepted at once and finished by the Curator's pending loop: read `pending` for how
   *  it is going. */
  | { verb: 'delete-post'; channelID: string; publishedAt: string }
  /** Block a person. Accepted at once; the Curator works out what the block takes, writes
   *  the block record, unfollows them, withdraws likes and pins of their things, takes
   *  reposts of them down, removes them from `removeFrom` and leaves their `leave`. Not
   *  cancellable: a block is lifted by unblocking. */
  | { verb: 'block'; did: string; removeFrom?: string[]; leave?: string[] }
  /** Lift a block, and put back the follows, likes and reposts it took. */
  | { verb: 'unblock'; did: string }
  /** Set or clear the profile's avatar and cover; a field left out is not touched. Accepted
   *  at once; the picked images upload from the device that staged them, then the profile
   *  names them and what they replace is freed. Cancellable until the profile names them. */
  | { verb: 'set-profile-images'; avatar?: ImageChange; cover?: ImageChange }
  /** Say something on a post, or reply to something said on one. Accepted at once with the
   *  moment it was said, which is its address; its words and files go up from the device that
   *  staged them, then the Curator writes the signed record — sealed, and naming whose post
   *  it is, as what it knows of the channel says. Cancellable until the record is written. */
  | {
      verb: 'comment'
      on: CommentOn
      /** The content hash of what it answers, as shown — as a gesture's version. */
      version: string
      body: string
      facets?: CommentFacet[]
      files?: PostFile[]
    }
  /** Take back something this identity said. Done when answered. */
  | { verb: 'withdraw-comment'; on: CommentOn; commentID: string }
  /** Like a post, one file of it, or a comment. Signed and written when answered; answers
   *  whether a record was written. Whose channel it is, the Curator works out. */
  | { verb: 'like'; on: GestureOn; version: string }
  /** Take a like back. Done when answered. */
  | { verb: 'unlike'; on: GestureOn }
  /** Seat a person in one of this identity's members-only channels and seal their
   *  invitation. Answers the seating. */
  | { verb: 'invite'; channelID: string; did: string }
  /** Take a person out of one of this identity's members-only channels. Answers how many
   *  of their seatings were standing. */
  | { verb: 'remove-member'; channelID: string; did: string }
  /** Ask to read a private channel, or take the request back. Answers the signed request.
   *  The Curator finds the channel's key in what it holds. */
  | {
      verb: 'request-access' | 'withdraw-request'
      channelID: string
      author: string
    }
  /** Answer a standing request to read one of this identity's private channels. */
  | {
      verb: 'approve-request' | 'deny-request'
      channelID: string
      did: string
    }
  /** Mute a person, or one channel. Muting again keeps when it was first made. */
  | { verb: 'mute-person' | 'unmute-person'; did: string }
  | { verb: 'mute-channel' | 'unmute-channel'; channelID: string }
  /** Take one file out of one of this identity's posts, named by the URL the post names it
   *  with. The post keeps its words, its other files and its place. Accepted at once and
   *  finished by the pending loop; cannot be cancelled. */
  | { verb: 'remove-file'; channelID: string; publishedAt: string; url: string }
  /** Off every screen and out of the directory once accepted — its settings entries go
   *  with the command — then marked deleted and freed by the pending loop. Cannot be
   *  cancelled. */
  | { verb: 'delete-channel'; channelID: string }
  /** Accepted at once with the post's `publishedAt`; its files upload from the device that
   *  staged them, then each channel is committed to. */
  | {
      verb: 'publish-post'
      channelIDs: string[]
      body?: string
      facets?: Facet[]
      files?: PostFile[]
    }
  /** Replace a post with a new version: the files it keeps are held, new ones staged. The
   *  Curator works out what the old version drops. Accepted at once; the old version shows
   *  until the new one is committed. */
  | {
      verb: 'edit-post'
      channelID: string
      publishedAt: string
      body?: string
      facets?: Facet[]
      files?: PostFile[]
    }
  /** Circulate a post, or a comment under one, in one of this identity's channels: a
   *  portal, no bytes. Accepted at once and finished by the pending loop; a newer repost or
   *  unrepost of the same target in the same channel replaces it while it is pending. */
  | {
      verb: 'repost'
      channelID: string
      target: PortalTarget
      /** The source channel's name, cached on the portal. */
      cachedName?: string
      /** The version circulated, as shown. */
      contentHash?: string
    }
  /** Stop circulating it in one of this identity's channels. As `repost`. */
  | { verb: 'unrepost'; channelID: string; target: PortalTarget }
  /** Keep something: a post, one of its files, a comment under it, or one of the comment's
   *  files. Accepted at once; the Curator reads it, mirrors its bytes into this identity's
   *  scope and records the pin. Pinning a post already kept brings the copy up to date.
   *  Cancellable until the pin is recorded. */
  | { verb: 'pin'; target: PinTarget }
  /** Stop keeping something, named as `pin` names it (or `library` and its `publishedAt`
   *  for a file saved straight to the library). Accepted at once; a pin of it still pending
   *  is cancelled. Pressing pin again undoes it. */
  | { verb: 'unpin'; target: PinTarget }
  /** Keep every post of somebody else's channel as it reads now. Accepted at once; the
   *  Curator reads the channel and pins each post not already kept. */
  | { verb: 'pin-channel'; channelID: string }
  /** Stop keeping every post of a channel; a file or comment of it kept on its own stays. */
  | { verb: 'unpin-channel'; channelID: string }
  /** Keep a picked file, staged on this device, in the library. Accepted at once with the
   *  moment it was saved; the Curator uploads it and records it as a library pin, titled by
   *  its name. Cancellable until the pin is recorded. */
  | {
      verb: 'save-to-library'
      stagedID: string
      mimeType: string
      filename?: string
    }
  /** Stop a publish or an edit that has not finished; the Curator gives back what it
   *  uploaded. One that reached its channel first stays. A delete cannot be cancelled, and
   *  neither can a repost, which the opposite press undoes. */
  | { verb: 'cancel'; commandID: string }
  /** Delete everything this identity holds on Sia. Answers `{deleted}` only once a listing
   *  finds nothing left; an error means something is still held. Runs while the caller
   *  waits. */
  | { verb: 'reset-account' }

/** What a pin or unpin is of. Mirrors `pin_curator::pins::PinTarget`: a post by its
 *  channel and `publishedAt`; one of its files adds the file's content hash; a comment under
 *  it adds the comment's address; one of the comment's files adds both. */
export type PinTarget = {
  channelID: string
  publishedAt: string
  comment?: { actor: string; createdAt: string }
  file?: string
}

/** What a comment is said on: a post, or a comment under it. Mirrors
 *  `pin_curator::pending::CommentOn`. */
export type CommentOn = {
  channelID: string
  publishedAt: string
  comment?: { actor: string; createdAt: string }
}

/** What a gesture is made on: a post, one file of it (by content hash), or a comment (by
 *  its own address). Mirrors `pin_curator::api::GestureOn`. */
export type GestureOn = {
  channelID: string
  publishedAt: string
  comment?: { actor: string; createdAt: string }
  attachment?: string
}

/** What a profile image save does to one image: set it to a staged picture, or clear it.
 *  Mirrors `pin_curator::pending::ImageChange`. */
export type ImageChange = { set: string } | 'remove'

/** A picked image for a channel: the staged file and its type. */
export type ImagePick = { stagedID: string; mimeType: string }

/** What a channel edit does to one of its images. */
export type ChannelImageChange = { set: ImagePick } | 'remove'

/** One of a post's files: staged on this device (`stage`), or already on Sia. Mirrors
 *  `pin_curator::pending::PostFile`. */
export type PostFile =
  | { from: 'staged'; stagedID: string; mimeType: string; filename?: string }
  | ({ from: 'held' } & AttachmentRef)

/** What the client wants to know. Mirrors `pin_curator::api::Read`. */
export type Read =
  | { read: 'settings' }
  /** Everything this identity muted and blocked. */
  | { read: 'moderation' }
  /** Every seating of one of this identity's channels, removed ones included. */
  | { read: 'roster'; channelID: string }
  /** Every channel this identity holds a membership in. */
  | { read: 'memberships' }
  /** This identity's own request about one channel, and its denial. */
  | { read: 'my-request'; channelID: string }
  /** Who is waiting on an answer, per private channel this identity owns. */
  | { read: 'requests' }
  | { read: 'pending' }
  | { read: 'pins' }
  | { read: 'account' }
  /** One channel this identity owns or reads. `fresh` when a person asked to refresh: read
   *  now rather than answered from what is held. */
  | { read: 'channel'; channelID: string; fresh?: boolean }
  /** Every object this identity's Sia scope holds, with its slabs and what it is. */
  | { read: 'slabs' }
  /** Somebody, read now and recorded; `view` when a page landed on them. Answers a
   *  `Visit` (`lib/visit`). */
  | { read: 'person'; did: string; view?: boolean }
  /** A channel named by its key and author, read now and recorded as a sighting; `view`
   *  when a page landed on it. Answers a `ChannelVisit` (`lib/visit`). */
  | {
      read: 'channel-by-key'
      channelKey: string
      author: string
      view?: boolean
    }
  /** Where putting the doc back from its Sia snapshot stands. */
  | { read: 'restore' }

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
  | { verb: 'remove-file'; channelID: string; publishedAt: string; url: string }
  | {
      verb: 'comment'
      on: CommentOn
      version: string
      body: string
      facets?: CommentFacet[]
      files?: PostFile[]
      createdAt: string
      device?: string
      uploaded: boolean
      attachments?: CommentAttachment[]
    }
  | { verb: 'delete-channel'; channelID: string }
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
      /** Once uploaded, the files it made and named, in order. */
      attachments?: AttachmentRef[]
    }
  | {
      verb: 'edit-post'
      channelID: string
      publishedAt: string
      body: string
      facets?: Facet[]
      files?: PostFile[]
      device?: string
      uploaded: boolean
      attachments?: AttachmentRef[]
    }
  | {
      verb: 'repost'
      channelID: string
      target: PortalTarget
      repostedAt: string
      cachedName?: string
      contentHash?: string
    }
  | { verb: 'unrepost'; channelID: string; target: PortalTarget }
  | {
      verb: 'set-profile-images'
      avatar?: ImageChange
      cover?: ImageChange
      savedAt: string
      device?: string
      uploaded: boolean
    }
  | {
      verb: 'create-channel'
      channelID: string
      name: string
      description: string
      visibility: 'public' | 'private' | 'secret'
      showOnProfile: boolean
      avatar?: ImagePick
      cover?: ImagePick
      createdAt: string
      device?: string
      uploaded: boolean
      /** Its manifest is committed; it can no longer be cancelled. */
      committed?: boolean
    }
  | { verb: 'block'; did: string; removeFrom: string[]; leave: string[] }
  | { verb: 'unblock'; did: string }
  | { verb: 'pin'; target: PinTarget; pinnedAt: string }
  | { verb: 'unpin'; target: PinTarget }
  | { verb: 'pin-channel'; channelID: string }
  | { verb: 'unpin-channel'; channelID: string }
  | {
      verb: 'save-to-library'
      file: PostFile
      savedAt: string
      device?: string
      /** Whether its file is on Sia, so any device can finish it. */
      uploaded: boolean
    }
  | {
      verb: 'edit-channel'
      channelID: string
      name?: string
      description?: string
      comments?: boolean
      avatar?: ChannelImageChange
      cover?: ChannelImageChange
      device?: string
      uploaded: boolean
      /** The edited manifest is committed; it can no longer be cancelled. */
      committed?: boolean
    }
) & {
  id: string
  at: string
  lastError?: string
  /** Cancelled, and being given back. */
  cancelled?: boolean
}

/** What each read answers with. */
type ReadAnswers = {
  settings: Settings
  moderation: Moderation
  roster: Seat[]
  memberships: { channelID: string; membership: Membership }[]
  'my-request': MyRequestRecords
  requests: Record<string, JoinRequest[]>
  pending: PendingCommand[]
  pins: HeldPin[]
  account: AccountSnapshot
  /** The manifest's JSON as its author wrote it, so its key order is the author's. */
  channel: string
  slabs: SlabObject[]
  person: Visit
  'channel-by-key': ChannelVisit
  restore: RestoreView
}

/** One object the scope holds, and what this identity knows it as. Mirrors
 *  `pin_curator::slabs::LabelledObject`. */
export type SlabObject = PinnedObjectInfo & { label?: string }

/** Where a restore stands. Mirrors `pin_curator::restore::Phase`. */
export type RestorePhase = 'pending' | 'ready' | 'unknown' | 'outdated'

/** What the `restore` read answers. Mirrors `pin_curator::restore::View`: core (the
 *  snapshot's first object, which settings live in) and the index chunks after it. */
export type RestoreView = {
  core: RestorePhase
  index: Exclude<RestorePhase, 'outdated'>
  lastError?: string
}

/** One thing this identity keeps, as the `pins` read answers it: the pin record, with the
 *  target a `pin` or `unpin` names it by. Mirrors `pin_curator::pins::PinnedRecord` and
 *  `pins::view`. */
export type HeldPin = PinnedItemRef & { target: PinTarget }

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

/** How far each upload this device is running has got, by command id: shards sent, and an
 *  ESTIMATE of how many there will be, which sent can pass. Only the device holding a
 *  publish's files has a number for it. Memory only on the Curator's side, so it is asked
 *  for rather than read from the doc. */
export async function pendingProgress(): Promise<
  Record<string, [sent: number, expected: number]>
> {
  if (inTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return JSON.parse(await invoke<string>('curator_pending_progress'))
  }
  await ensureWasm()
  return JSON.parse(pending_progress())
}
