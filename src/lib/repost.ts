// Resolving a portal: turning a repost reference into the post it names.
//
// A portal carries no bytes and no key — only an address — so reading one has to find K
// first. Two ways, and the order matters:
//
//   1. WHAT THE READER ALREADY HOLDS. Subscribed to that channel, or its owner? Then K is
//      in hand and usually the manifest is too, and the answer needs no network at all.
//   2. THE AUTHOR'S OWN FLOOR RUNG, for a channel this identity has no relationship with:
//        did:dht -> `_dir` -> their directory blob -> K
//                -> the channel's K-derived locator -> the manifest -> the item
//
// Rung 2 is three DHT resolves and three Sia reads, and none of it needs the author
// online. Cost there scales with DISTINCT SOURCES rather than with portal count — ten
// portals into one channel share one directory read and one manifest read, which is what
// the per-pass memo below is for.
//
// ## Why holding K comes first, and what that means for revocation
//
// A repost is revocable by the person reposted: un-advertise the channel and every portal
// to it goes dark. That works because rung 2 fetches K from their directory rather than
// remembering it from when the portal was made — so the directory read is the revocation
// check, can be made cheap, and must not be cached away. A cache that outlived a pass
// would have to stay revalidation-shaped (keep K to render, still ask the directory)
// rather than skip-shaped.
//
// But it revokes DISCOVERY, not access to somebody already holding K. A subscriber was
// given the key and can read the channel whether or not it is still advertised, so asking
// the author's directory about a channel this reader is subscribed to answers the wrong
// question — and answers it wrongly, since a directory that is merely stale would report
// a post the reader can plainly see as unavailable. Hence rung 1, which is also why a
// portal to your OWN post resolves with no network at all.
//
// ## Counts and comments come from the same rung the post did
//
// A row's counts are read from this identity's own doc, and what fills that cache is a
// pass over a channel it has a relationship with — the pull loop for a subscription, the
// engagement loop for one it owns. A portal into a stranger's channel has neither, so
// nothing would ever write counts for it and the row would render bare beside a post that
// plainly has them. Rung 2 is therefore also where the channel's published counts get
// cached, for exactly the reason it is where the manifest gets read: no pass covers this
// channel, so this read is the only one there is.
//
// ## Absence has two forms and they are not interchangeable
//
// Reading nothing is never the same as reading that there is nothing — the mistake this
// codebase has made three times (the orphan sweep, the settings wipe, the identity
// publisher). So a failed read is `unreachable` and retryable, while `deleted` and
// `unavailable` are things the network positively said. They differ from each other too:
// a deleted post is permanent, because a re-publish would get a new publishedAt and so a
// new address, where an un-advertised channel can be advertised again.

import type { FeedChannel, FeedEntry } from '../core/feed'
import type {
  ChannelImage,
  ChannelManifest,
  CommentPortal,
  ItemRef,
  RepostRef,
} from '../core/types'
import type { PublishedComment } from './channelConversations'
import { resolveChannelViaLocator } from './channelLocator'
import type { DirectoryChannel } from './directories'
import type { KnownChannel } from './sightings'
import { lookUpPerson } from './visit'

/** What a portal names. Just the address — the parts of a `RepostRef` that identify the
 *  source, without the parts that are about this copy of it.
 *
 *  `comment` narrows it from the post to one remark made under the post. */
export type PortalTarget = {
  didDht: string
  channelID: string
  publishedAt: string
  comment?: CommentPortal
}

/** What the source channel turned out to be, for a portal that resolved. Enough to render
 *  the post under its ORIGINAL identity, which is whose name a portal shows. */
export type PortalSource = {
  channelID: string
  channelKey: string
  name: string
  avatar?: ChannelImage
  authorDidDht: string
}

export type PortalOutcome =
  /** The post is there — and, for a portal naming one, the comment too. */
  | {
      state: 'resolved'
      item: ItemRef
      source: PortalSource
      comment?: PublishedComment
    }
  /** The post is there and the host is not publishing this comment on it.
   *
   *  RETRYABLE, and this is the row the post case does not have. A comment's address is
   *  derived from who wrote it and when, so nobody can reassign it — which means a comment
   *  taken down and put back comes back at the SAME address, where a re-published post takes
   *  a new `publishedAt` and is gone forever. Neutral about why on purpose: the commenter
   *  withdrawing it and the host declining to publish it are indistinguishable from out
   *  here, and that indistinguishability is the moderation property, not a gap in this. */
  | { state: 'unpublished' }
  /** Their channel was read and this post is not in it: the author retracted it.
   *  PERMANENT — a re-publish takes a new publishedAt, so nothing will ever appear at
   *  this address again. A reader shows nothing; the owner is offered a dismiss. */
  | { state: 'deleted' }
  /** Their directory was read and no longer advertises this channel: access withdrawn
   *  rather than content retracted. Retryable, because advertising is reversible. */
  | { state: 'unavailable' }
  /** Nothing could be read — their directory or the channel's pointer didn't answer.
   *  Says nothing about whether the post exists. Retryable. */
  | { state: 'unreachable' }

/** Whether a portal's outcome will ever change on its own. Only a retract is final; the
 *  other two are the network being unreadable or an author being un-advertised, and both
 *  can come back. */
export function isPermanent(outcome: PortalOutcome): boolean {
  return outcome.state === 'deleted'
}

/** The address part of a portal, dropping what is about this copy of it. */
export function targetOf(repost: RepostRef): PortalTarget {
  return {
    didDht: repost.didDht,
    channelID: repost.channelID,
    publishedAt: repost.publishedAt,
    comment: repost.comment,
  }
}

/** A channel this identity already has a relationship with: subscribed to it, or its
 *  owner. Both mean K was handed over, which is the whole of what rung 2 goes looking
 *  for. */
export type HeldChannel = {
  channelKey: string
  /** The manifest already in hand, when there is one. Present for anything the feed has
   *  loaded, which makes the read free rather than merely cheap. */
  manifest?: ChannelManifest
}

/** What this identity holds for a portal's source, or null when it holds nothing.
 *
 *  Injected rather than read from the stores here, so this module stays testable and off
 *  the store graph — the same seam `FetchChannel` uses. */
export type HeldChannels = (target: PortalTarget) => HeldChannel | null

/** Cache what one source channel publishes about its posts — counts and conversations —
 *  so a portal row shows what a subscriber's row shows.
 *
 *  Injected for the same reason `held` is, and called only from rung 2: a channel this
 *  identity already holds has its engagement on the way through the ordinary subscribed
 *  path, so warming there would spend DHT resolves and Sia reads on work already done. */
export type WarmChannel = (
  channelID: string,
  channelKey: string,
  author: string,
  manifest: ChannelManifest,
) => void

/** One post's conversation as this identity currently holds it, or null when it holds none.
 *
 *  Read through THE HOST, never the commenter's own published records, and that is the whole
 *  of what makes moderation mean anything: resolving from the commenter would circulate a
 *  comment the host had declined, rendered as though it sat on their post. It also makes
 *  un-including one take every portal to it dark, which is the same revocability an
 *  un-advertised channel already has.
 *
 *  Injected like `held` and `warm`, so this module stays off the store graph. Null means not
 *  read rather than empty — a conversation nobody has cached yet says nothing about whether
 *  a comment is published, and treating it as absence is how a read becomes a verdict. */
export type ReadConversation = (
  target: PortalTarget,
) => Promise<PublishedComment[] | null>

/** What a portal needs of its author's directory: the channels it advertises, and whether
 *  it was read now or is the record held for them. */
type Directory = { channels: DirectoryChannel[]; held: boolean }

export type PortalResolver = {
  resolve: (target: PortalTarget) => Promise<PortalOutcome>
}

/** A resolver for one pass over some portals.
 *
 *  The memos live on the resolver rather than in the module, so their lifetime is the
 *  caller's and is obvious from the call site: a feed build makes one, uses it for every
 *  portal in the feed, and drops it. Nothing persists, so the next pass asks the network
 *  again — which is what keeps the directory read doing its job as the revocation check.
 *
 *  Promises are memoized rather than results, so two portals into one channel resolved
 *  concurrently share the one read instead of racing two. */
export function makePortalResolver(
  appKeyHex: string,
  held: HeldChannels = () => null,
  warm: WarmChannel = () => {},
  conversation: ReadConversation = async () => null,
): PortalResolver {
  const directories = new Map<string, Promise<Directory | null | undefined>>()
  const manifests = new Map<string, Promise<ChannelManifest | null>>()
  // Counts are per channel rather than per post, so ten portals into one source want one
  // read of them — the same amortization the two memos above are for.
  const warmed = new Set<string>()

  // undefined = the read failed (unreachable); null = read fine, nothing published. Along
  // the ladder, so an author offline past their packet's expiry is read from the record
  // held for them, marked `held`.
  const directory = (didDht: string) => {
    let p = directories.get(didDht)
    if (!p) {
      p = lookUpPerson(appKeyHex, didDht).then(
        (read): Directory | null | undefined =>
          read.kind === 'read'
            ? {
                channels: read.record.channels,
                held: read.freshness === 'held',
              }
            : read.kind === 'absent'
              ? null
              : undefined,
        () => undefined,
      )
      directories.set(didDht, p)
    }
    return p
  }

  // Keyed by author and K together: what a manifest is checked against is part of what
  // was read.
  const manifest = (channelKey: string, author: string) => {
    const at = `${author} ${channelKey}`
    let p = manifests.get(at)
    if (!p) {
      p = resolveChannelViaLocator(channelKey, author).catch(() => null)
      manifests.set(at, p)
    }
    return p
  }

  return {
    async resolve(target: PortalTarget): Promise<PortalOutcome> {
      // Rung 1: already holding K. Never `unavailable` from here — that state means the
      // author is not sharing this channel with us, and they demonstrably are.
      const mine = held(target)
      if (mine) {
        const source =
          mine.manifest ?? (await manifest(mine.channelKey, target.didDht))
        if (!source) return { state: 'unreachable' }
        return narrow(
          found(target, source, mine.channelKey),
          target,
          conversation,
        )
      }

      // Rung 2: no relationship with this channel, so ask its author.
      const doc = await directory(target.didDht)
      // Unread and read-as-absent are the same to us here: a directory that is missing
      // entirely is the author unreachable, not the author saying anything.
      if (!doc) return { state: 'unreachable' }

      const advertised = doc.channels.find(
        (c) => c.channelID === target.channelID,
      )
      // Only a directory read now says the author stopped sharing it: a held one predates
      // whatever they advertised since.
      if (!advertised)
        return { state: doc.held ? 'unreachable' : 'unavailable' }

      const source = await manifest(advertised.key, target.didDht)
      // A pointer that does not answer says nothing about the post. Propagation lag on
      // the DHT looks exactly like this, so it must not read as a retract.
      if (!source) return { state: 'unreachable' }

      const outcome = found(target, source, advertised.key, advertised.name)
      // Only for a portal that resolved: the other outcomes have no row to put numbers
      // beside, and a channel that could not be read is not one to go asking about.
      //
      // BEFORE narrowing to a comment, deliberately. This is what fetches the host's
      // conversations, so a portal to a comment on a channel we have no relationship with
      // resolves its post now and its comment on a later pass, once the warm has landed.
      // Waiting on it here would make every portal in the feed wait on a Sia read.
      if (outcome.state === 'resolved' && !warmed.has(target.channelID)) {
        warmed.add(target.channelID)
        warm(target.channelID, advertised.key, target.didDht, source)
      }
      return narrow(outcome, target, conversation)
    },
  }
}

/** Narrow a resolved post to the one comment a portal names, when it names one.
 *
 *  Left alone for a portal to the post itself, which is every portal published before this
 *  existed. */
async function narrow(
  outcome: PortalOutcome,
  target: PortalTarget,
  conversation: ReadConversation,
): Promise<PortalOutcome> {
  if (outcome.state !== 'resolved' || !target.comment) return outcome

  const held = await conversation(target)
  // Not read is not absent. A conversation nobody has cached yet says nothing about whether
  // the host publishes this comment, and the warm above is what fills it in — so this is the
  // ordinary state on a first pass over a cold portal, not a failure.
  if (!held) return { state: 'unreachable' }

  const said = held.find(
    (c) =>
      c.actor === target.comment?.actor &&
      c.createdAt === target.comment?.createdAt,
  )
  // Read, and the host is not publishing it. Retryable: the address is the commenter's own,
  // so it can come back.
  if (!said) return { state: 'unpublished' }

  return { ...outcome, comment: said }
}

/** The item a portal names inside a manifest now in hand, or the news that it is gone.
 *
 *  Shared by both rungs, because from here they are the same question and answering it
 *  twice is how they would come to differ. */
function found(
  target: PortalTarget,
  source: ChannelManifest,
  channelKey: string,
  advertisedName?: string,
): PortalOutcome {
  const item = source.items.find((i) => i.publishedAt === target.publishedAt)
  if (!item) return { state: 'deleted' }
  return {
    state: 'resolved',
    item,
    source: {
      channelID: target.channelID,
      channelKey,
      // What their manifest says now, over what a directory or a portal cached earlier.
      name: source.name || advertisedName || '',
      avatar: source.avatar,
      authorDidDht: target.didDht,
    },
  }
}

/** A resolved source, as the feed presents it. A portal shows the post under the
 *  ORIGINAL channel's identity, and that identity is did:dht-native — the source is
 *  reached through their directory, which has no atproto handle in it. Empty handle is
 *  what a did:dht subscription already carries, so a portal row and a subscribed row
 *  render through the same path. */
export function channelOfSource(source: PortalSource): FeedChannel {
  return {
    authorHandle: '',
    authorDidDht: source.authorDidDht,
    channelID: source.channelID,
    name: source.name,
    avatar: source.avatar,
  }
}

/** The address to circulate for a post shown in the feed, or null when it cannot be
 *  circulated.
 *
 *  Two conditions, and the second is the interesting one.
 *
 *  The source author has to be NAMED, because a portal is `(didDht, channelID,
 *  publishedAt)` and there is nothing to point at without the first. A pre-did:dht
 *  channel carries no such name.
 *
 *  And the source channel has to be PUBLIC. Reposting out of an unlisted channel would
 *  publish its existence to the reposter's subscribers, which is the one property that
 *  tier has — and it would not work anyway, since the portal's read capability comes from
 *  the author's directory and an unlisted channel is deliberately not in it. Twitter and
 *  Mastodon both refuse the same thing for the same reason. So the refusal is honest
 *  rather than enforced: hiding the gesture says out loud what the mechanism would do
 *  silently.
 *
 *  A post ALREADY reaching the feed through a portal is public by construction — it was
 *  read out of an author's directory, and only public channels are advertised there. That
 *  is also why reposting a repost points at the original: an entry's `channel` is whose
 *  post it is, never who passed it along, so the address never accumulates a chain.
 *
 *  Unknown reads as no. Being unable to tell whether a channel is unlisted is not a
 *  reason to treat it as public. What is known comes from `useKnownChannel` — the
 *  manifest when one is held or on screen, else what a visit recorded — so a channel only
 *  browsed answers the same as one this identity reads. */
export function repostTargetFor(
  entry: FeedEntry,
  known: KnownChannel | undefined,
): PortalTarget | null {
  const { authorDidDht, channelID } = entry.channel
  if (!authorDidDht) return null

  const advertised = entry.repost !== undefined
  if (!advertised && known?.visibility !== 'public') return null

  return {
    didDht: authorDidDht,
    channelID,
    publishedAt: entry.item.publishedAt,
  }
}

/** The portal circulating one COMMENT, or null when that comment cannot be circulated.
 *
 *  Same rule as a post's, applied to the host: never out of a channel that isn't public.
 *  It is self-enforcing rather than merely policy — an unlisted channel is not in its
 *  author's directory, so a portal to one has nothing to resolve through — and hiding the
 *  gesture is honesty about a refusal the mechanism already makes.
 *
 *  It is the HOST's channel that has to be public, not the commenter's anything. The comment
 *  is published on the host's post and read through it, so what a portal needs is a door
 *  into the host's channel; the commenter has no channel in this at all. */
export function commentRepostTargetFor(
  comment: Pick<PublishedComment, 'actor' | 'createdAt'>,
  post: { channelID: string; publishedAt: string },
  host: KnownChannel | undefined,
): PortalTarget | null {
  if (!host?.author) return null
  if (host.visibility !== 'public') return null

  return {
    didDht: host.author,
    channelID: post.channelID,
    publishedAt: post.publishedAt,
    comment: { actor: comment.actor, createdAt: comment.createdAt },
  }
}
