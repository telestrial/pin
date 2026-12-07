import { Plus } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { advertisedChannels, buildProfileURL } from '../core/channels'
import type { FeedEntry } from '../core/feed'
import { viewFeed } from '../core/feedView'
import { followsOfOthers } from '../core/followers'
import type { PersonTally } from '../core/identityDoc'
import {
  buildProfileFeed,
  includedOnProfile,
  PROFILE_FEED_LIMIT,
} from '../core/profileFeed'
import { withPublishing } from '../core/publishing'
import {
  CHANNEL_MANIFEST_VERSION,
  type ChannelManifest,
  type FollowEdge,
  type OwnedChannel,
} from '../core/types'
import {
  type ChannelProfile,
  readCachedManifest,
  readOwnManifest,
} from '../lib/channelLocator'
import { copyLink } from '../lib/copyLink'
import { type DirectoryChannel, readDirectory } from '../lib/directories'
import { formatBytes } from '../lib/format'
import {
  usePersonFollowerCount,
  usePersonFollowers,
} from '../lib/hooks/useFollowers'
import { useItemBlobURL } from '../lib/hooks/useItemBytes'
import { useModeration } from '../lib/hooks/useModeration'
import { useDeletingPosts, usePublishing } from '../lib/hooks/usePending'
import { useShownManifests } from '../lib/hooks/useShownManifests'
import { readChannelNow, type Visit, visitPerson } from '../lib/visit'
import { useAuthStore } from '../stores/auth'
import { renderable, useFeedStore } from '../stores/feed'
import { ChannelAvatar } from './channel/ChannelAvatar'
import { ChannelHeroCard } from './channel/ChannelHeroCard'
import { FeedList } from './FeedList'
import { FollowHandleButton } from './FollowHandleButton'
import { ModerationMenu } from './ModerationMenu'
import { PersonRow } from './PersonRow'
import { Menu, MenuItem, MoreButton } from './ui/Menu'
import { Stat } from './ui/Stat'

type ChannelEntry = {
  authorDID: string
  authorHandle: string
  channelID: string
  manifest: ChannelManifest
  /** This channel's K, as its author publishes it. Handed to the page a card opens, which
   *  for somebody else's channel is the only way it can be read. */
  channelKey: string
  /** Whether its posts belong in the feed below. Absent means yes — see
   *  `includedOnProfile`. Carried here because all three sources of a channel publish it
   *  (settings for your own, the crawl's record and the author's directory for somebody
   *  else's) and the feed is built from whichever one answered. */
  showOnProfile?: boolean
  /** A private channel this identity may see the page of and not read: `manifest` then
   *  holds its profile and no posts. */
  membersOnly?: boolean
  /** Not read yet: `manifest` holds only the name the author's directory gives it, so every
   *  advertised channel has a card from the first step, and this one fills in when read. */
  named?: boolean
}

/** A card for a channel known only from the author's directory: its name, and whether its
 *  page is members-only. */
function namedEntry(author: string, c: DirectoryChannel): ChannelEntry {
  const card = profileEntry(
    c.channelID,
    c.key,
    author,
    { name: c.name } as ChannelProfile,
    c.showOnProfile,
  )
  return {
    ...card,
    membersOnly: c.visibility === 'private' || undefined,
    named: true,
  }
}

/** A card for a channel whose page is all this identity may see: its profile, with no
 *  posts behind it, so the feed takes nothing from it. */
function profileEntry(
  channelID: string,
  channelKey: string,
  author: string,
  profile: ChannelProfile,
  showOnProfile?: boolean,
): ChannelEntry {
  const manifest = {
    version: CHANNEL_MANIFEST_VERSION,
    authorPubkey: '',
    authorDidDht: author,
    publishedAt: '',
    items: [],
    ...profile,
  } as ChannelManifest
  return {
    ...entry(channelID, channelKey, manifest, showOnProfile),
    membersOnly: true,
  }
}

/** The profile fields this page renders.
 *
 *  Narrower than `ProfileRecord` on purpose, because it is the shape all THREE sources
 *  have to produce — settings for your own, a record the crawl holds, and a document
 *  resolved over the network — and the page should not know which one it got. */
type DisplayProfile = {
  username?: string
  displayName?: string
  bio?: string
  avatarURL?: string
  coverURL?: string
}

function entry(
  channelID: string,
  channelKey: string,
  manifest: ChannelManifest,
  showOnProfile?: boolean,
): ChannelEntry {
  return {
    authorDID: '',
    authorHandle: '',
    channelID,
    channelKey,
    manifest,
    showOnProfile,
  }
}

/** The advertised channels this device already holds, out of the shared doc (`sub/<id>`),
 *  and a named card for each one it does not, so every card appears in the same step.
 *  (John, 2026-12-06: a private channel this identity cannot read has no held manifest,
 *  and filled in a step after the public ones.)
 *
 *  A hero card needs the same manifest the feed reads, and for a channel you subscribe to
 *  the pull loop has already put it in the doc — so the card costs a doc read where it
 *  used to cost a DHT lookup and a Sia download to arrive at the same bytes. The page was
 *  the one reader skipping a rung the ladder defines.
 *
 *  Nothing is written back. `sub/` has one writer, and it sweeps the collection down to
 *  the subscription set every pull pass, so a stranger's manifest recorded here is deleted
 *  on the next one — two whole-doc Sia mirrors to cache nothing. */
async function cachedChannels(
  appKeyHex: string | null,
  author: string,
  channels: DirectoryChannel[],
): Promise<ChannelEntry[]> {
  if (!appKeyHex) return []
  return Promise.all(
    channels.map(async (c): Promise<ChannelEntry> => {
      const manifest = await readCachedManifest(
        appKeyHex,
        c.channelID,
        c.key,
        author,
      )
      return manifest
        ? entry(c.channelID, c.key, manifest, c.showOnProfile)
        : namedEntry(author, c)
    }),
  )
}

/** Each advertised channel's manifest, read by the Curator from the key their directory
 *  publishes (`readChannelNow`: no view counted, what it names recorded).
 *
 *  Runs even for a channel a card already rendered from the cache — the same thing landing
 *  means for the profile above. `sub/` is only as fresh as the pull loop that fills it, and
 *  landing on a page is going to look.
 *
 *  `held` is what is already on screen, and a channel whose re-read fails keeps its card:
 *  the network saying nothing is not the author saying the channel is gone. A channel in
 *  neither is dropped rather than failing the page — one missing hero card is a better
 *  answer than a profile that would not open. A private channel this identity is not a
 *  member of still has a page to show, from its profile. */
async function resolveChannels(
  author: string,
  channels: { channelID: string; key: string; showOnProfile?: boolean }[],
  held: ChannelEntry[],
): Promise<ChannelEntry[]> {
  const onScreen = new Map(held.map((c) => [c.channelID, c]))
  const resolved = await Promise.all(
    channels.map(async (c): Promise<ChannelEntry | null> => {
      const read = await readChannelNow(c.key, author).catch(() => null)
      if (read?.kind === 'read')
        return entry(c.channelID, c.key, read.manifest, c.showOnProfile)
      if (read?.kind === 'membersOnly')
        return profileEntry(
          c.channelID,
          c.key,
          author,
          read.profile,
          c.showOnProfile,
        )
      // A named card stays while the channel could not be reached, as the directory still
      // lists it; a read that says it is not there takes it away.
      const shown = onScreen.get(c.channelID)
      if (
        shown?.named &&
        (read?.kind === 'absent' ||
          read?.kind === 'gone' ||
          read?.kind === 'notInvited')
      )
        return null
      return shown ?? null
    }),
  )
  return resolved.filter((c): c is ChannelEntry => c !== null)
}

type State =
  | { kind: 'loading' }
  | { kind: 'not-found' }
  | {
      kind: 'loaded'
      did: string
      profile: DisplayProfile | null
      ownChannels: ChannelEntry[]
      // Channel-follows from the identity-doc (did:dht + channelID + cached
      // name, no K). Lightweight rows — they link to the author's directory
      // rather than opening the channel directly (viewing needs K, which a
      // follow edge doesn't carry).
      follows: FollowEdge[]
      // People followed wholesale. Published in the directory and walked by the crawl
      // since the day it shipped, and shown nowhere until now — so a profile reported
      // only the channels somebody followed and never the people.
      //
      // One list with the channel-follows, because they are one act at two grains: you
      // follow a person, or you follow one of their voices. Both are public, both put
      // their author on the crawl's frontier.
      handleFollows: string[]
      /** Their published person-follow tally, where the directory carries one. Absent on
       *  your own profile, whose tally is read locally as the engagement loop folds it. */
      followersTally?: PersonTally | null
    }
  | { kind: 'error'; message: string }

/** This identity's own directory, out of local state.
 *
 *  The same three parts a resolved one has, from the sources the publisher reads: settings
 *  for the profile, the advertised set and the follows, and the doc for each manifest. A
 *  manifest that isn't in the doc yet is SKIPPED rather than resolved — the record is
 *  written as part of the commit that publishes a channel, so its absence means a channel
 *  this device has not synced, and one missing hero card is a better answer than a network
 *  round trip on a screen that is otherwise instant. */
async function readOwnDirectory(
  profile: DisplayProfile | null,
  myChannels: OwnedChannel[],
  follows: FollowEdge[],
  handleFollows: string[],
): Promise<{
  profile: DisplayProfile | null
  ownChannels: ChannelEntry[]
  follows: FollowEdge[]
  handleFollows: string[]
}> {
  const { storedKeyHex } = useAuthStore.getState()
  const advertised = advertisedChannels(myChannels)
  const resolved = storedKeyHex
    ? await Promise.all(
        advertised.map(async (c): Promise<ChannelEntry | null> => {
          const manifest = await readOwnManifest(
            storedKeyHex,
            c.channelID,
            c.channelKey,
          )
          return manifest
            ? entry(c.channelID, c.channelKey, manifest, c.showOnProfile)
            : null
        }),
      )
    : []
  return {
    profile,
    ownChannels: resolved.filter((c): c is ChannelEntry => c !== null),
    follows,
    handleFollows,
  }
}

export function HandleDirectory({
  handle: rawHandle,
  onBack,
  onItemClick,
  onChannelClick,
  onHandleClick,
  onEditPost,
  onEditProfile,
  onCreate,
  sidebar,
  rightSidebar,
}: {
  handle: string
  // Optional: present when the directory was reached contextually (a
  // @handle click somewhere with a calling view to return to). Absent
  // when reached as primary nav from the sidebar's My Profile — no
  // Back affordance renders in that case.
  onBack?: () => void
  // Opening a post from the feed below. The same handler the home feed and a
  // channel page take, so a post opened from a profile reads identically and
  // comes back here.
  onItemClick: (entry: FeedEntry) => void
  onChannelClick: (
    authorHandle: string,
    channelID: string,
    channelKey: string,
  ) => void
  onHandleClick: (handle: string) => void
  /** Opening the editor for one of your own posts, from its ⋯. */
  onEditPost?: (entry: FeedEntry) => void
  // Only wired when the directory belongs to the signed-in user. Home
  // skips passing this when isSelf would be false, so an undefined here
  // is the signal to ProfileHeader to hide the Edit affordance.
  onEditProfile?: () => void
  // Create a new channel. Gated to self by the render below; the handler
  // itself carries the Bluesky-session gate (same as onEditProfile).
  onCreate?: () => void
  sidebar: React.ReactNode
  rightSidebar: React.ReactNode
}) {
  const myDidDht = useAuthStore((s) => s.myDidDht)
  const [state, setState] = useState<State>({ kind: 'loading' })
  // Read off the crawl's index, for your own profile as much as anybody's: a follow lives
  // in the follower's directory, so even your own followers are only knowable by having
  // read the people who follow you. The list and the number are one read, so they cannot
  // disagree.
  const followers = usePersonFollowers(rawHandle.replace(/^@+/, ''))

  // Defensive normalize: callers should pass a bare handle, but a stray
  // leading `@` (from a paste, say) shouldn't break the lookup.
  const handle = rawHandle.replace(/^@+/, '')

  useEffect(() => {
    let cancelled = false
    if (!handle) {
      setState({ kind: 'not-found' })
      return
    }
    setState({ kind: 'loading' })

    async function load() {
      // Identities are did:dht now — resolve the identity-doc off atproto
      // (pkarr → Sia): profile + advertised public channels (each via its
      // locator) + the channel-follow edges. A non-did:dht handle (a legacy
      // pre-cutover channel/sub that never got a did:dht) simply doesn't
      // resolve — replace-don't-bridge.
      if (!handle.startsWith('did:dht:')) {
        if (!cancelled) setState({ kind: 'not-found' })
        return
      }
      const { storedKeyHex } = useAuthStore.getState()
      if (!storedKeyHex) {
        if (!cancelled) setState({ kind: 'not-found' })
        return
      }
      // YOUR OWN directory is assembled from local state, by the effect below, rather
      // than resolved here. Every part of it is
      // something the Curator publishes FROM: the profile, the advertised set and the
      // follow edges are settings, and each manifest is in the doc under `channel/<id>`.
      // So resolving your own did:dht spends a DHT lookup and a Sia download to learn
      // what this process already holds — and worse, it shows what was last PUBLISHED, so
      // a channel you created a minute ago is missing from your own profile until the
      // identity loop's next pass.
      //
      // What this gives up is that your profile page no longer doubles as proof that the
      // publish is working. That belongs on the Curate page, which reports the identity
      // loop's every pass, rather than being inferred from a screen that has another job.
      if (handle === useAuthStore.getState().myDidDht) return

      // Rung one: what the crawl already recorded. The header and the follow list are on
      // screen for the price of a doc read, where they used to wait on a DHT lookup and a
      // Sia download — and no card claims anything about channels until the read below
      // says so, because an empty list here renders nothing rather than "none".
      const indexed = await readDirectory(storedKeyHex, handle)
      if (indexed && !cancelled) {
        // The profile and the follow edges, which the record carries whole — and the cards
        // for whichever channels it names that this device already holds. The record
        // carries each channel's K but not its manifest, so a card it cannot answer from
        // the doc is left for the read below rather than resolved from here: that would be
        // a DHT lookup and a Sia download which the revalidation then pays again.
        //
        // The channel list is the CRAWL's, so it is only as fresh as its last pass — a
        // channel published since then is missing and one withdrawn since is still here.
        // Both are settled by the read below, which is what landing is for.
        const fromIndex = await cachedChannels(
          storedKeyHex,
          handle,
          indexed.channels,
        )
        if (cancelled) return
        setState({
          kind: 'loaded',
          did: handle,
          profile: indexed.profile,
          ownChannels: fromIndex,
          follows: indexed.follows ?? [],
          handleFollows: indexed.handleFollows ?? [],
          followersTally: indexed.followers ?? null,
        })
      }

      // Rung two, and it runs even when the index answered — this is what landing means.
      // The index is only ever as fresh as the crawl's last pass, so a rename, a new
      // channel or a channel withdrawn shows up on this page only if it goes and looks.
      // The Curator reads and records in one go, so the next landing is a doc read.
      const visit = await visitPerson(handle).catch(
        (err): Visit => ({
          kind: 'unreachable',
          reason: err instanceof Error ? err.message : String(err),
        }),
      )
      if (visit.kind === 'unreachable') {
        // A re-read that reached nobody leaves a page the index rendered standing, for
        // the reason an absence below does.
        if (indexed) return
        throw new Error(visit.reason)
      }
      const doc = visit.kind === 'read' ? visit.record : null
      if (!doc) {
        // Never over a page that already rendered. A resolve that did not answer says
        // nothing about whether this identity exists, and turning that into "not found"
        // is an inability to read converted into a decision.
        if (!cancelled && !indexed) setState({ kind: 'not-found' })
        return
      }
      // The cards this device holds, on screen before the re-read below goes out for them.
      const cached = await cachedChannels(storedKeyHex, handle, doc.channels)
      if (cancelled) return
      if (cached.length > 0) {
        setState({
          kind: 'loaded',
          did: handle,
          profile: doc.profile,
          ownChannels: cached,
          // Defaulted for an identity that follows nobody, or one published before the
          // field existed; the Rust parse is tolerant field by field for the same reason.
          follows: doc.follows ?? [],
          handleFollows: doc.handleFollows ?? [],
          followersTally: doc.followers ?? null,
        })
      }

      const ownChannels = await resolveChannels(handle, doc.channels, cached)
      if (!cancelled) {
        setState({
          kind: 'loaded',
          did: handle,
          profile: doc.profile,
          ownChannels,
          // Defaulted for an identity that follows nobody, or one published before the
          // field existed; the Rust parse is tolerant field by field for the same reason.
          follows: doc.follows ?? [],
          handleFollows: doc.handleFollows ?? [],
          followersTally: doc.followers ?? null,
        })
      }
    }

    load().catch((err) => {
      if (!cancelled) {
        setState({
          kind: 'error',
          message: err instanceof Error ? err.message : String(err),
        })
      }
    })

    return () => {
      cancelled = true
    }
  }, [handle])

  const isSelf = !!myDidDht && myDidDht === handle
  // Your own directory is read again whenever the settings it is built from move, since
  // they move while the page is open: a profile's images land when their upload finishes,
  // after the save has returned you here, and a channel is recorded when its commit lands.
  // No loading state on a re-read, so the page does not flash.
  const ownProfile = useAuthStore((s) => s.profile)
  const ownChannels = useAuthStore((s) => s.myChannels)
  const ownFollows = useAuthStore((s) => s.follows)
  const ownHandleFollows = useAuthStore((s) => s.handleFollows)
  useEffect(() => {
    if (!isSelf) return
    let cancelled = false
    readOwnDirectory(ownProfile, ownChannels, ownFollows, ownHandleFollows)
      .then((local) => {
        if (!cancelled) setState({ kind: 'loaded', did: handle, ...local })
      })
      .catch((err) => {
        if (!cancelled) {
          setState({
            kind: 'error',
            message: err instanceof Error ? err.message : String(err),
          })
        }
      })
    return () => {
      cancelled = true
    }
  }, [isSelf, handle, ownProfile, ownChannels, ownFollows, ownHandleFollows])
  // A did:dht is a long key; show a short readable form in the status/heading
  // copy (`did:dht:…db4o`), falling back to the raw value for anything else.
  const shortHandle = handle.startsWith('did:dht:')
    ? `did:dht:…${handle.replace(/^did:dht:/, '').slice(-6)}`
    : handle

  // Inline back pill, used by loading / not-found / error states (no
  // cover banner there to overlay on). The loaded state renders its
  // own Back overlay on top of the cover banner.
  const inlineBackButton = onBack ? (
    <button
      type="button"
      onClick={onBack}
      className="self-start inline-flex items-center px-2.5 py-1 text-xs font-medium text-neutral-600 hover:text-neutral-900 bg-neutral-100 hover:bg-neutral-200 rounded-full transition-colors cursor-pointer"
    >
      Back
    </button>
  ) : null

  return (
    <div className="flex-1 p-6 lg:min-h-0">
      <div className="flex flex-col gap-6 lg:h-full lg:min-h-0 lg:flex-row lg:items-start">
        {sidebar}
        <div className="flex-1 min-w-0 space-y-5 lg:max-h-full lg:overflow-y-auto">
          {state.kind === 'loading' && (
            <div className="bg-white border border-neutral-200 rounded-lg p-5 flex flex-col gap-4">
              {inlineBackButton}
              <p className="text-center text-sm text-neutral-500">
                Loading {shortHandle}…
              </p>
            </div>
          )}

          {state.kind === 'not-found' && (
            <div className="bg-white border border-neutral-200 rounded-lg p-5 flex flex-col gap-4">
              {inlineBackButton}
              <div className="text-center space-y-2">
                <h1 className="text-lg font-semibold text-neutral-900">
                  {shortHandle}
                </h1>
                <p className="text-sm text-neutral-500">
                  That identity doesn't resolve.
                </p>
              </div>
            </div>
          )}

          {state.kind === 'error' && (
            <div className="bg-white border border-neutral-200 rounded-lg p-5 flex flex-col gap-4">
              {inlineBackButton}
              <div className="text-center space-y-2">
                <h1 className="text-lg font-semibold text-neutral-900">
                  {shortHandle}
                </h1>
                <p className="text-sm text-red-600">
                  Failed to load: {state.message}
                </p>
              </div>
            </div>
          )}

          {state.kind === 'loaded' && (
            <LoadedDirectory
              handle={handle}
              did={state.did}
              isSelf={isSelf}
              profile={state.profile}
              ownChannels={state.ownChannels}
              follows={state.follows}
              handleFollows={state.handleFollows}
              followers={followers}
              followersTally={state.followersTally ?? null}
              onBack={onBack}
              onItemClick={onItemClick}
              onChannelClick={onChannelClick}
              onHandleClick={onHandleClick}
              onEditPost={onEditPost}
              onEditProfile={isSelf ? onEditProfile : undefined}
              onCreate={isSelf ? onCreate : undefined}
            />
          )}
        </div>
        {rightSidebar}
      </div>
    </div>
  )
}

function LoadedDirectory({
  handle,
  did,
  isSelf,
  profile,
  ownChannels,
  follows,
  handleFollows,
  followers,
  followersTally,
  onBack,
  onItemClick,
  onChannelClick,
  onHandleClick,
  onEditPost,
  onEditProfile,
  onCreate,
}: {
  handle: string
  did: string
  isSelf: boolean
  profile: DisplayProfile | null
  ownChannels: ChannelEntry[]
  follows: FollowEdge[]
  handleFollows: string[]
  /** Null while the index is still being counted — blank rather than a claimed zero. */
  followers: string[] | null
  followersTally: PersonTally | null
  onBack?: () => void
  onItemClick: (entry: FeedEntry) => void
  onChannelClick: (
    authorHandle: string,
    channelID: string,
    channelKey: string,
  ) => void
  onHandleClick: (handle: string) => void
  /** Opening the editor for one of your own posts, from its ⋯. */
  onEditPost?: (entry: FeedEntry) => void
  onEditProfile?: () => void
  onCreate?: () => void
}) {
  // A follow of your own channel is authorship rather than attention — see
  // `followsOfOthers`. Filtered once, so the count, the list and the empty check cannot
  // end up with three readings of what "following" means.
  const others = followsOfOthers(did, follows, handleFollows)
  // The person's published tally where there is one — strangers who followed by knock
  // included — and never below the list this device can show.
  const followerCount = usePersonFollowerCount(
    did,
    followersTally,
    followers?.length ?? null,
  )
  const followingCount = others.follows.length + others.handleFollows.length

  const isEmpty = !profile && ownChannels.length === 0 && followingCount === 0

  // Built from the manifests the cards above already hold, so the feed costs no network of
  // its own: a card needs a manifest and a manifest carries the items. Rebuilt whenever the
  // channel set changes, which is what a landing does twice — cached cards, then the re-read
  // that replaces them.
  //
  // A profile is a place you went to, so it shows a muted person's posts — see `hideMuted`.
  const sortOrder = useAuthStore((s) => s.feedSortOrder)
  const moderation = useModeration()
  const deleting = useDeletingPosts()
  // Your own posts on their way, on your own profile, in the channels it shows.
  const publishing = usePublishing()
  // These channels are not in the feed store, so tell portal resolution they are on screen,
  // and render their reposts from the cache it fills — the one every list reads.
  const shownManifests = useMemo(
    () =>
      Object.fromEntries(
        ownChannels
          .filter(includedOnProfile)
          .map((c) => [c.channelID, c.manifest]),
      ),
    [ownChannels],
  )
  useShownManifests(shownManifests)
  const portals = useFeedStore((s) => s.portals)
  const entries = useMemo(
    () =>
      viewFeed(
        withPublishing(
          buildProfileFeed(did, ownChannels, renderable(portals)),
          publishing.filter(
            (p) =>
              p.channel.authorDidDht === did &&
              ownChannels.some(
                (c) =>
                  c.channelID === p.channel.channelID && includedOnProfile(c),
              ),
          ),
        ),
        moderation,
        {
          order: sortOrder,
          hideMuted: false,
          limit: PROFILE_FEED_LIMIT,
          deleting,
        },
      ),
    [did, ownChannels, portals, moderation, sortOrder, deleting, publishing],
  )
  // Through the same predicate the feed builds on, rather than a second spelling of it —
  // the two disagreeing would render a heading over a feed that excluded everything.
  const included = ownChannels.filter(includedOnProfile)

  return (
    <div className="space-y-5">
      <ProfileHeader
        handle={handle}
        did={did}
        isSelf={isSelf}
        profile={profile}
        followingCount={followingCount}
        followerCount={followerCount}
        onBack={onBack}
        onEdit={onEditProfile}
      />

      {isEmpty && (
        <div className="bg-white border border-neutral-200 rounded-lg p-8 text-center text-sm text-neutral-500">
          No Pin profile yet.
        </div>
      )}

      {/* The channels this person owns, as a strip above their posts — cover art (or an
          identity gradient) forward, unlabeled (naming parked). On your own profile the
          badge also carries storage bytes (you own these); on someone else's it's item
          count only.

          Two across and half-height, where this used to be a column of full-bodied cards.
          The page is a feed now, so its channels are the masthead rather than the content,
          and somebody with four of them should not need a scroll to reach their first post.
          Create sits IN the grid rather than above it for the same reason — as one more
          cell, it is the same affordance at a fraction of the height. No noun on it: the
          naming question is parked. */}
      {(ownChannels.length > 0 || onCreate) && (
        <div className="grid gap-3 sm:grid-cols-2">
          {ownChannels.map((c) => {
            const count = c.manifest.items.length
            const items = c.membersOnly
              ? 'Private'
              : `${count} ${count === 1 ? 'item' : 'items'}`
            // A public channel not read yet has no count to show.
            const badge =
              c.named && !c.membersOnly
                ? undefined
                : isSelf
                  ? `${items} · ${formatBytes(channelContentBytes(c.manifest))}`
                  : items
            return (
              <ChannelHeroCard
                key={`${c.authorDID}:${c.channelID}`}
                channelID={c.channelID}
                channelName={c.manifest.name}
                authorHandle={c.authorHandle}
                avatar={c.manifest.avatar}
                cover={c.manifest.cover}
                description={c.manifest.description}
                badge={badge}
                compact
                onClick={() =>
                  onChannelClick(c.authorHandle, c.channelID, c.channelKey)
                }
              />
            )
          })}
          {onCreate && (
            <button
              type="button"
              onClick={onCreate}
              className="h-28 flex items-center justify-center gap-2 rounded-lg border-2 border-dashed border-neutral-200 bg-white text-sm font-medium text-neutral-500 hover:border-green-400 hover:text-green-700 hover:bg-green-50/40 transition-colors cursor-pointer"
            >
              <Plus className="size-5" />
              Create
            </button>
          )}
        </div>
      )}

      {/* What this person publishes, across every channel they chose to stand for them.
          One feed rather than a list per channel: a profile is one person, and which of
          their voices a post came from is a line on the row.

          Rendered whenever a channel is included, so an author with nothing published yet
          is told so rather than shown a page that stops at their channels. */}
      {included.length > 0 && (
        <div className="space-y-2">
          <h2 className="text-xs font-medium text-neutral-500 uppercase tracking-wide px-1">
            Posts
          </h2>
          <FeedList
            entries={entries}
            emptyText="Nothing published yet."
            onItemClick={onItemClick}
            // A row names the channel that wrote it, and this page holds that channel's K —
            // so opening it from here carries the key the same way opening its card does. A
            // row whose channel is not in this list is one this page did not produce, and
            // there is no key to hand on.
            onChannelClick={(handle, id) =>
              onChannelClick(
                handle,
                id,
                ownChannels.find((c) => c.channelID === id)?.channelKey ?? '',
              )
            }
            onHandleClick={onHandleClick}
            onEditPost={onEditPost}
          />
        </div>
      )}

      {followingCount > 0 && (
        <Section title="Following">
          {/* People, then channels — each one to one with the thing followed. A person
              followed is their profile feed; a channel followed is that channel. */}
          {others.handleFollows.map((d) => (
            <PersonRow key={d} didDht={d} onHandleClick={onHandleClick} />
          ))}
          {others.follows.map((f) => (
            <FollowRow
              key={`${f.didDht}:${f.channelID}`}
              edge={f}
              onHandleClick={onHandleClick}
            />
          ))}
        </Section>
      )}

      {followers && followers.length > 0 && (
        <Section
          title="Followers"
          note={
            followerCount !== null && followerCount > followers.length
              ? `The ${followers.length} you know of`
              : undefined
          }
        >
          {/* The people who follow this person. Among the identities this device has
              read, like the count: graph-scoped, honest, and incomplete. */}
          {followers.map((d) => (
            <PersonRow key={d} didDht={d} onHandleClick={onHandleClick} />
          ))}
        </Section>
      )}
    </div>
  )
}

function ProfileHeader({
  handle,
  did,
  isSelf,
  profile,
  followingCount,
  followerCount,
  onBack,
  onEdit,
}: {
  handle: string
  did: string
  isSelf: boolean
  profile: DisplayProfile | null
  followingCount: number
  followerCount: number | null
  onBack?: () => void
  onEdit?: () => void
}) {
  // The identity is a did:dht key — show a short, readable form
  // (`did:dht:…db4o`) as the fallback label when there's no chosen @name.
  const handleLabel = `did:dht:…${handle.replace(/^did:dht:/, '').slice(-6)}`
  // Twitter/Bluesky-shape layout: cover banner at the top of the card
  // (full-bleed, clipped to the card's top corners), avatar overlapping
  // the cover's bottom edge with a white ring, then identity row + Edit
  // affordance, then bio. Back lives overlaid on the cover when present
  // (no Back when reached via primary nav from the sidebar).
  return (
    // The clip is on the cover, not the card: the card holds the ⋯ menu, whose list opens
    // below it and would be cut off at the card's edge.
    <div className="bg-white border border-neutral-200 rounded-lg">
      <div className="relative rounded-t-[7px] overflow-hidden">
        {profile?.coverURL ? (
          <CoverBanner coverURL={profile.coverURL} contentHash={undefined} />
        ) : (
          // Always-on placeholder so the avatar's overlap has something to
          // overlap. Subtle gradient reads more "intentional empty" than a
          // flat neutral fill.
          <div className="h-32 bg-linear-to-br from-neutral-100 to-neutral-200" />
        )}
        {onBack && (
          <button
            type="button"
            onClick={onBack}
            className="absolute top-3 left-3 inline-flex items-center px-2.5 py-1 text-xs font-medium text-white bg-black/40 hover:bg-black/60 backdrop-blur-sm rounded-full transition-colors cursor-pointer"
          >
            Back
          </button>
        )}
      </div>
      <div className="px-5 pb-5">
        <div className="flex items-start gap-4">
          {/* -mt-10 lives only on the avatar wrapper so the avatar pulls
              up into the cover; the text column stays in normal flow
              below the cover edge. relative z-10 forces the avatar
              onto a stacking layer above the cover so the overlap
              portion paints on top of the cover image instead of
              under it (the cover container's position:relative would
              otherwise let it cover the avatar's top half). */}
          <div className="relative z-10 -mt-10 rounded-full ring-4 ring-white shrink-0">
            <ProfileAvatar profile={profile} handle={handle} />
          </div>
          <div className="flex-1 min-w-0 flex items-start justify-between gap-3 pt-3">
            <div className="min-w-0 flex items-center gap-5">
              <div className="min-w-0 space-y-0.5">
                <div className="text-lg font-semibold text-neutral-900 truncate">
                  {profile?.displayName ||
                    (profile?.username
                      ? `@${profile.username}`
                      : `@${handleLabel}`)}
                </div>
                {/* The chosen @-name is what people read; there's no atproto
                    address underneath anymore, so no suffix — just the @-name
                    (or the short did fallback when unnamed). */}
                <div className="text-sm text-neutral-500 truncate">
                  @{profile?.username || handleLabel}
                </div>
              </div>
              <Stat value={followingCount} label="Following" />
              <Stat value={followerCount} label="Followers" />
            </div>
            {isSelf && onEdit && (
              <button
                type="button"
                onClick={onEdit}
                className="shrink-0 inline-flex items-center px-2.5 py-1 text-xs font-medium text-neutral-600 hover:text-neutral-900 bg-neutral-100 hover:bg-neutral-200 rounded-full transition-colors cursor-pointer"
              >
                {profile ? 'Edit profile' : 'Set up profile'}
              </button>
            )}
            {/* Handle-follow: follow the whole person (their did:dht) — an
                iroh edge in local settings + the identity-doc. Shown on
                another person's identity. */}
            {!isSelf && (
              <div className="shrink-0">
                <FollowHandleButton
                  subjectDidDht={did}
                  subjectHandle={profile?.username ?? handleLabel}
                />
              </div>
            )}
            {isSelf ? (
              <div className="shrink-0">
                <Menu trigger={(props) => <MoreButton {...props} />}>
                  <MenuItem
                    onSelect={() => void copyLink(buildProfileURL(did))}
                  >
                    Copy link
                  </MenuItem>
                </Menu>
              </div>
            ) : (
              <div className="shrink-0">
                <ModerationMenu
                  did={did}
                  name={profile?.username ?? handleLabel}
                  link={buildProfileURL(did)}
                />
              </div>
            )}
          </div>
        </div>
        {profile?.bio && (
          <p className="text-sm text-neutral-700 whitespace-pre-wrap pt-3">
            {profile.bio}
          </p>
        )}
        {isSelf && !profile && (
          <p className="text-xs text-neutral-400 pt-3">No Pin profile yet.</p>
        )}
      </div>
    </div>
  )
}

function ProfileAvatar({
  profile,
  handle,
}: {
  profile: DisplayProfile | null
  handle: string
}) {
  // Mirrors ChannelAvatar's mark fallback: render bytes if avatarURL is
  // set + resolves; otherwise show a hash-derived letter mark.
  if (profile?.avatarURL) {
    return <AvatarImage avatarURL={profile.avatarURL} handle={handle} />
  }
  return <HandleMark handle={handle} />
}

function AvatarImage({
  avatarURL,
  handle,
}: {
  avatarURL: string
  handle: string
}) {
  // Profile records don't carry a contentHash field today; cache by URL.
  const { url, error } = useItemBlobURL(
    avatarURL,
    'image/jpeg', // mime is just a Blob hint; image element will sniff
    undefined,
  )
  if (error || !url) return <HandleMark handle={handle} />
  return (
    <img
      src={url}
      alt=""
      className="size-20 shrink-0 rounded-full object-cover bg-neutral-100"
    />
  )
}

function CoverBanner({
  coverURL,
  contentHash,
}: {
  coverURL: string
  contentHash: string | undefined
}) {
  const { url, error } = useItemBlobURL(coverURL, 'image/jpeg', contentHash)
  if (error || !url) {
    return <div className="h-32 bg-neutral-100" />
  }
  return (
    <img src={url} alt="" className="w-full h-32 object-cover bg-neutral-100" />
  )
}

// Hash-based letter mark for profiles (no cover/avatar fallback).
// Mirrors ChannelMark but seeded by handle.
function HandleMark({ handle }: { handle: string }) {
  const PALETTE: [string, string][] = [
    ['#fee2e2', '#991b1b'],
    ['#fed7aa', '#9a3412'],
    ['#fef3c7', '#854d0e'],
    ['#d9f99d', '#3f6212'],
    ['#bbf7d0', '#14532d'],
    ['#a7f3d0', '#065f46'],
    ['#99f6e4', '#115e59'],
    ['#bae6fd', '#075985'],
    ['#bfdbfe', '#1e40af'],
    ['#c7d2fe', '#3730a3'],
    ['#ddd6fe', '#5b21b6'],
    ['#f5d0fe', '#86198f'],
    ['#fbcfe8', '#9d174d'],
  ]
  let h = 0
  for (let i = 0; i < handle.length; i++) {
    h = (h * 31 + handle.charCodeAt(i)) | 0
  }
  const [bg, fg] = PALETTE[Math.abs(h) % PALETTE.length]
  const letter = (handle.match(/\p{L}/u)?.[0] ?? '?').toUpperCase()
  return (
    <div
      aria-hidden="true"
      style={{ backgroundColor: bg, color: fg }}
      className="size-20 shrink-0 rounded-full flex items-center justify-center text-2xl font-semibold select-none"
    >
      {letter}
    </div>
  )
}

function Section({
  title,
  note,
  children,
}: {
  title: string
  /** A line under the title, for when the list is not the whole of what its title counts. */
  note?: string
  children: React.ReactNode
}) {
  return (
    <div className="space-y-2">
      <h2 className="text-xs font-medium text-neutral-500 uppercase tracking-wide px-1">
        {title}
      </h2>
      {note && <p className="text-xs text-neutral-500 px-1">{note}</p>}
      <div className="bg-white border border-neutral-200 rounded-lg divide-y divide-neutral-100">
        {children}
      </div>
    </div>
  )
}

// Total content bytes a channel holds — post bodies + their attachments — from
// the manifest items. Coalesces missing byteSize to 0 (legacy/corrupt items
// undercount rather than NaN-poison the sum). Same number My Storage shows.
function channelContentBytes(manifest: ChannelManifest): number {
  return manifest.items.reduce((sum, item) => {
    const attBytes =
      item.attachments?.reduce((s, a) => s + (a.byteSize ?? 0), 0) ?? 0
    return sum + (item.byteSize ?? 0) + attBytes
  }, 0)
}

// A channel-follow edge (did:dht + channelID, no K). Lightweight row — clicking
// navigates to the author's directory (viewing the channel directly needs K, which a
// follow edge doesn't carry), where the channel resolves properly from the advertised
// list.
function FollowRow({
  edge,
  onHandleClick,
}: {
  edge: FollowEdge
  onHandleClick: (handle: string) => void
}) {
  const name = useFollowedChannelName(edge)
  return (
    <button
      type="button"
      onClick={() => onHandleClick(edge.didDht)}
      className="w-full p-3 flex gap-3 items-center text-left hover:bg-neutral-50 cursor-pointer transition-colors"
    >
      <ChannelAvatar
        channelID={edge.channelID}
        channelName={name}
        authorHandle=""
        size="md"
      />
      <div className="flex-1 min-w-0">
        <div className="text-sm font-semibold text-neutral-900 truncate">
          {name}
        </div>
      </div>
    </button>
  )
}

/** What a followed channel is called, from what this device holds about it.
 *
 *  A follow names no channel: the name is the channel's own, so it is read where the
 *  channel says it — the manifest the feed holds for anything read, a channel owned here,
 *  or the author's directory as the crawl last read it, which advertises every public
 *  channel by name. The id stands in until one of them answers. */
function useFollowedChannelName(edge: FollowEdge): string {
  const held = useFeedStore((s) => s.manifests[edge.channelID]?.name)
  const owned = useAuthStore(
    (s) => s.myChannels.find((c) => c.channelID === edge.channelID)?.name,
  )
  const storedKeyHex = useAuthStore((s) => s.storedKeyHex)
  const [advertised, setAdvertised] = useState<string | undefined>(undefined)

  useEffect(() => {
    if (held || owned || !storedKeyHex) return
    let cancelled = false
    void readDirectory(storedKeyHex, edge.didDht).then((record) => {
      if (cancelled) return
      setAdvertised(
        record?.channels.find((c) => c.channelID === edge.channelID)?.name,
      )
    })
    return () => {
      cancelled = true
    }
  }, [held, owned, storedKeyHex, edge.didDht, edge.channelID])

  return held || owned || advertised || edge.channelID
}
