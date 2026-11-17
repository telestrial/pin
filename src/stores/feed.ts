import { create } from 'zustand'
import {
  buildHomeFeed,
  contributingChannelOf,
  entriesForManifest,
  type FeedEntry,
  type FeedFetchError,
  type FetchChannel,
  portalKey,
  portalsIn,
  type ResolvedPortalEntry,
} from '../core/feed'
import type { ChannelManifest, SubscriptionRef } from '../core/types'
import {
  channelOfSource,
  type PortalOutcome,
  type PortalResolver,
  targetOf,
} from '../lib/repost'
import type { GoneWhy } from '../lib/visit'

// Channels are read via the locator (pkarr → Sia). That reader needs the Sia
// sdk, so App injects it (useChannelReader) once connected. Until then reads
// can't work anyway — this default just fails loudly rather than falling back
// to atproto. Exported so useChannelReader shares the same identity: refresh
// compares against it to skip the boot-race load (see refresh below).
export const notReady: FetchChannel = () =>
  Promise.reject(new Error('channel reader not initialized'))

// Portals resolved this session, keyed by `portalKey`.
//
// In memory rather than in the doc, deliberately for now: the directory read inside a
// resolve IS the check that a source author still advertises the channel, and that is
// the only reason un-advertising takes a repost down. A cache that outlived the session
// would have to keep asking anyway, so persisting it is a later optimization with its
// own shape rather than a free win.
type PortalCache = Record<string, PortalOutcome>

/** What the collation can actually render: the resolved ones, under the original's
 *  identity. Rebuilt per collation, which is a handful of entries at friend scale. */
export function renderable(
  portals: PortalCache,
): Record<string, ResolvedPortalEntry | undefined> {
  const out: Record<string, ResolvedPortalEntry> = {}
  for (const [key, outcome] of Object.entries(portals)) {
    if (outcome.state !== 'resolved') continue
    out[key] = {
      item: outcome.item,
      channel: channelOfSource(outcome.source),
      // Carried through so the row can show WHAT was circulated. Without it a comment
      // portal would render as its post, claiming somebody circulated something they did
      // not.
      comment: outcome.comment && {
        actor: outcome.comment.actor,
        createdAt: outcome.comment.createdAt,
        body: outcome.comment.body,
        sig: outcome.comment.sig,
        bodyURL: outcome.comment.bodyURL,
        attachments: outcome.comment.attachments,
        facets: outcome.comment.facets,
      },
    }
  }
  return out
}

/** Whether a portal is still worth a read.
 *
 *  A retract is the only final answer: the address is `(author, channel, publishedAt)`
 *  and a re-publish takes a new publishedAt, so nothing will ever appear at that one
 *  again. Everything else can come back — an un-advertised channel can be advertised
 *  again, and an unreachable one is the network rather than an answer — but neither is
 *  re-read here on a timer. They get another chance the next time a pass runs.
 *
 *  A portal already in hand is left alone: re-reading a post that is showing correctly
 *  spends three network round trips to learn nothing. Following the author's edits is
 *  the accelerant rung's job, not this one's. */
function worthAsking(known: PortalOutcome | undefined): boolean {
  return known === undefined || known.state !== 'deleted'
}

/** Every manifest whose reposts a list may render: what the feed reads, and what any page
 *  is showing besides. Keyed by channel, so one channel on two pages is one entry. */
export function manifestsOnScreen(s: {
  manifests: Record<string, ChannelManifest>
  shown: Record<string, Record<string, ChannelManifest>>
}): Record<string, ChannelManifest> {
  return Object.assign({}, ...Object.values(s.shown), s.manifests)
}

type FeedState = {
  entries: FeedEntry[]
  errors: FeedFetchError[]
  manifests: Record<string, ChannelManifest>
  // What each portal in those manifests turned out to be. Read by a row so the owner
  // of a channel can be told which of theirs has gone dead, and by the resolution pass
  // so it knows what is still worth asking about.
  portals: PortalCache
  /** Manifests a page is showing that the feed does not hold — a channel only browsed, the
   *  channels on somebody's profile — by the page showing them. Read by portal resolution
   *  alongside `manifests`, so every list of posts gets its reposts from the one cache
   *  rather than only Home. Memory only, and gone when the page unmounts. */
  shown: Record<string, Record<string, ChannelManifest>>
  // Channels this identity reads that the Curator judged gone, and why
  // (`pin_curator::gone`). Their posts are kept out of the feed; the sidebar says why.
  gone: Record<string, GoneWhy>
  loading: boolean
  lastRefreshedAt: string | null
  // How channels are read. Defaults to a not-ready reject; App injects the
  // locator reader (pkarr → Sia) once the sdk exists. Pluggable here (not
  // imported) to keep this store off the auth store — auth already imports
  // feed, so the reverse would be a circular import.
  channelReader: FetchChannel
  setChannelReader: (reader: FetchChannel) => void
  // `fresh` bypasses the read cache — pass it for an explicit user Refresh, leave
  // it off for background/boot loads that should take the fast path.
  refresh: (subscriptions: SubscriptionRef[], fresh?: boolean) => Promise<void>
  refreshChannel: (sub: SubscriptionRef, fresh?: boolean) => Promise<void>
  // Read the portals the current manifests name, and re-collate once they answer.
  // Separate from `refresh` because these are reads of OTHER people's channels along
  // their own floor rung, and holding the feed on the slowest stranger would keep every
  // post off the screen.
  resolvePortals: (
    resolver: PortalResolver,
    subscriptions: SubscriptionRef[],
  ) => Promise<void>
  // Reflect a manifest already in hand (e.g. just committed to the locator by
  // the author) — rebuild the channel's entries + cache the manifest, no read.
  applyManifest: (sub: SubscriptionRef, manifest: ChannelManifest) => void
  setManifest: (channelID: string, manifest: ChannelManifest) => void
  show: (page: string, manifests: Record<string, ChannelManifest>) => void
  unshow: (page: string) => void
  removeChannel: (channelID: string) => void
  // Record the Curator's verdict on a channel: a reason takes its posts out of the feed,
  // null puts the channel back for its next read to fill in.
  setGone: (channelID: string, why: GoneWhy | null) => void
  reset: () => void
}

// When each channel was last taken out of the feed, by a count of removals. A refresh
// reads every channel it was given and writes the whole result at the end, so a channel
// taken out while it ran — deleted, unwatched, a followed author's channel gone from their
// profile — would come back with whatever its read found, an error for one whose bytes
// were reclaimed. A refresh drops what was removed after it started.
let removals = 0
const removedAt = new Map<string, number>()

export const useFeedStore = create<FeedState>()((set, get) => ({
  entries: [],
  errors: [],
  manifests: {},
  portals: {},
  shown: {},
  gone: {},
  loading: false,
  lastRefreshedAt: null,
  channelReader: notReady,
  setChannelReader: (reader) => set({ channelReader: reader }),
  refresh: async (subscriptions, fresh = false) => {
    // Boot race: on the connect commit HomeFeed's load effect (a child effect)
    // fires before App's useChannelReader (a parent effect) injects the real
    // reader, so channelReader is still the not-ready placeholder here. Skip
    // rather than paint a "channel reader not initialized" error flash —
    // useChannelReader re-runs refresh with the real reader a beat later.
    if (get().channelReader === notReady) return
    set({ loading: true })
    const startedAt = removals
    // Pass the current manifests as the stale-while-revalidate fallback so a
    // channel that momentarily fails to re-resolve (DHT lag) keeps its
    // last-known content instead of dropping out of the feed.
    const result = await buildHomeFeed(
      subscriptions,
      get().channelReader,
      get().manifests,
      fresh,
      renderable(get().portals),
    )
    const gone = (channelID: string) =>
      (removedAt.get(channelID) ?? 0) > startedAt ||
      get().gone[channelID] !== undefined
    set({
      entries: result.entries.filter(
        (e) => !gone(contributingChannelOf(e).channelID),
      ),
      errors: result.errors.filter((e) => !gone(e.channelID)),
      manifests: Object.fromEntries(
        Object.entries(result.manifests).filter(([id]) => !gone(id)),
      ),
      lastRefreshedAt: new Date().toISOString(),
      loading: false,
    })
  },
  refreshChannel: async (sub, fresh = false) => {
    try {
      const manifest = await get().channelReader(
        // The did:dht every manifest is checked against. A subscription naming nobody
        // has nothing to check against, and its read fails as unverifiable.
        sub.didDht ?? '',
        sub.channelID,
        sub.channelKey,
        fresh,
      )
      get().applyManifest(sub, manifest)
    } catch (e) {
      console.warn(
        `Failed to refresh channel ${sub.authorHandle}/${sub.channelID}:`,
        e,
      )
    }
  },
  resolvePortals: async (resolver, subscriptions) => {
    const known = get().portals
    const pending = portalsIn(manifestsOnScreen(get())).filter((r) =>
      worthAsking(known[portalKey(r)]),
    )
    if (pending.length === 0) return

    const answers = await Promise.all(
      pending.map(async (repost) => {
        const outcome = await resolver.resolve(targetOf(repost))
        return [portalKey(repost), outcome] as const
      }),
    )

    set((s) => {
      const portals = { ...s.portals }
      for (const [key, outcome] of answers) {
        // A failed read never displaces a post already in hand. It says nothing about
        // that post, and letting it clear one would make a slow DHT look to a reader
        // exactly like the author having retracted it.
        if (outcome.state === 'unreachable' && portals[key]) continue
        portals[key] = outcome
      }
      // Collate again: a portal reaches the feed through its channel's manifest, and
      // no manifest has changed — only what its portals turned out to be.
      const shown = renderable(portals)
      const entries = subscriptions.flatMap((sub) => {
        const manifest = s.manifests[sub.channelID]
        return manifest ? entriesForManifest(sub, manifest, shown) : []
      })
      return { portals, entries }
    })
  },
  applyManifest: (sub, manifest) =>
    set((s) => {
      // A channel judged gone shows none of its posts, whatever reaches the feed for it.
      if (s.gone[sub.channelID] !== undefined) return s
      // What this channel contributed, which for a portal is the channel circulating
      // it rather than the one that wrote it. Matching on `e.channel` would leave a
      // portal behind as a duplicate every time its channel updated.
      const others = s.entries.filter((e) => {
        const from = contributingChannelOf(e)
        return !(
          from.authorHandle === sub.authorHandle &&
          from.channelID === sub.channelID
        )
      })
      const fresh = entriesForManifest(sub, manifest, renderable(s.portals))
      return {
        entries: [...others, ...fresh],
        manifests: { ...s.manifests, [sub.channelID]: manifest },
      }
    }),
  setManifest: (channelID, manifest) =>
    set((s) => ({
      manifests: { ...s.manifests, [channelID]: manifest },
    })),
  show: (page, manifests) =>
    set((s) => ({ shown: { ...s.shown, [page]: manifests } })),
  unshow: (page) =>
    set((s) => {
      if (!(page in s.shown)) return s
      const { [page]: _, ...shown } = s.shown
      return { shown }
    }),
  removeChannel: (channelID) => {
    removedAt.set(channelID, ++removals)
    set((s) => {
      const { [channelID]: _, ...remainingManifests } = s.manifests
      return {
        // What this channel contributed. A portal in some OTHER channel that happens to
        // point at this one stays: it is reachable through the author's directory, not
        // through a subscription this identity just dropped.
        entries: s.entries.filter(
          (e) => contributingChannelOf(e).channelID !== channelID,
        ),
        errors: s.errors.filter((e) => e.channelID !== channelID),
        manifests: remainingManifests,
      }
    })
  },
  setGone: (channelID, why) => {
    if ((get().gone[channelID] ?? null) === why) return
    if (why === null) {
      set((s) => {
        const { [channelID]: _, ...gone } = s.gone
        return { gone }
      })
      return
    }
    get().removeChannel(channelID)
    set((s) => ({ gone: { ...s.gone, [channelID]: why } }))
  },
  reset: () =>
    set({
      entries: [],
      errors: [],
      manifests: {},
      portals: {},
      shown: {},
      gone: {},
      loading: false,
      lastRefreshedAt: null,
    }),
}))
