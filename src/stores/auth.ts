import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { FeedSortOrder } from '../core/feedView'
import { PROFILE_LEXICON, type ProfileRecord } from '../core/profile'
import type { SiaClient } from '../core/siaClient'
import type {
  ChannelVisibility,
  FollowEdge,
  OwnedChannel,
  SubscriptionRef,
  ThemeMode,
} from '../core/types'
import type { Settings } from '../lib/api'
import { APP_KEY, type RelayPreset } from '../lib/constants'
import { useActionStore } from './actionQueue'
import { useFeedStore } from './feed'
import { usePinStore } from './pin'

export type AuthStep =
  | 'loading'
  | 'welcome'
  | 'connect'
  | 'approve'
  | 'recovery'
  | 'connected'

// Re-exported so existing `import { ThemeMode } from '../stores/auth'` sites
// keep working; the type itself lives in core/types (used by the settings
// serializer, which mustn't import a store).
export type { FeedSortOrder, ThemeMode }

type AuthState = {
  client: SiaClient | null
  storedKeyHex: string | null
  indexerURL: string
  // Which relays this instance reaches the network through. Device-local like the
  // indexer beside it and for the same reason: a relay is a fact about where this
  // instance is running, so syncing it to a second device would send that one at a
  // loopback address. Read when the endpoint binds, so a change takes a reload.
  relayPreset: RelayPreset
  customPkarrRelays: string[]
  customIrohRelays: string[]
  step: AuthStep
  error: string | null
  approvalURL: string | null
  // THIS IDENTITY'S SETTINGS, AS THE CURATOR LAST ANSWERED THEM. A view, never a source:
  // the Curator holds them, a command changes them (`lib/api`), and `useSettings` puts
  // its answer here whenever the records move. Nothing here is persisted, and nothing in
  // the app writes these fields but `applySettings`.
  myChannels: OwnedChannel[]
  // The channels watched — read privately by the key a link gave.
  subscriptions: SubscriptionRef[]
  // Channels followed in public, and people followed in public.
  follows: FollowEdge[]
  handleFollows: string[]
  profile: ProfileRecord | null
  // Invitations to members-only channels turned down: the channel, and the seating it was
  // for. The membership is the Curator's record and stays; this is only whether the sidebar
  // still offers it, and an invitation back is a new seating, offered again.
  dismissedInvitations: { channelID: string; seatID: string }[]
  // This identity's own did:dht, derived from the Sia AppKey (HKDF, same as the
  // Curator / identity-doc). The self-sovereign "who am I" — used for isSelf and
  // profile navigation. Persisted for instant availability on boot; re-derived
  // at connect so it's never stale.
  myDidDht: string | null
  feedSortOrder: FeedSortOrder
  theme: ThemeMode
  // Whether the fields above are the Curator's answer yet. Until they are, they are empty
  // because nothing was read, which is not the same as an identity with no settings.
  settingsLoaded: boolean
  // True when THIS session just created a brand-new account (the "Create a new
  // account" onboarding path), so there is nothing to recover. Gates the settings
  // recovery-read: a new user never resolves the DHT locator (they create their
  // settings), while a restore / wiped-pointer boot does. Runtime-only (session-
  // scoped, never persisted): a later boot is no longer "just created".
  // Soft lock: when true, the connected surface is replaced by the lock
  // screen. The session (sdk, AppKey) stays live and the background runners
  // keep going — this is a visual gate, not a teardown — so unlocking is
  // instant. Runtime-only (not persisted): a real reload runs normal boot, so
  // you can never be stuck locked across a refresh.
  locked: boolean
  // The platform-appropriate Sia client is built by connectSiaClient (web = WASM,
  // desktop = native Tauri backend); the store just holds it and flips connected.
  setClient: (client: SiaClient) => void
  setStep: (step: AuthStep) => void
  setError: (error: string | null) => void
  setStoredKeyHex: (hex: string) => void
  setIndexerURL: (url: string) => void
  setRelays: (preset: RelayPreset, pkarr?: string[], iroh?: string[]) => void
  setApprovalURL: (url: string | null) => void
  setMyDidDht: (did: string) => void
  setFeedSortOrder: (order: FeedSortOrder) => void
  /** Put the Curator's answer in place. `useSettings` is the only caller. */
  applySettings: (settings: Settings) => void
  setLocked: (locked: boolean) => void
  reset: () => void
}

/** The Curator's settings in the shapes the app reads them in. */
function fromSettings(s: Settings) {
  return {
    myChannels: s.ownChannels.map(
      (c): OwnedChannel => ({
        channelID: c.channelID,
        channelKey: c.channelKey,
        name: c.name,
        createdAt: c.createdAt,
        visibility: c.visibility as ChannelVisibility,
        // Absent means shown, as the rest of the app reads it.
        ...(c.showOnProfile ? {} : { showOnProfile: false }),
      }),
    ),
    subscriptions: s.watches.map(
      (w): SubscriptionRef => ({
        authorHandle: '',
        authorDID: '',
        didDht: w.author,
        channelID: w.channelID,
        channelKey: w.channelKey,
        addedAt: w.at,
      }),
    ),
    follows: s.followedChannels.map(
      (f): FollowEdge => ({ didDht: f.author, channelID: f.channelID }),
    ),
    handleFollows: s.followedPeople.map((p) => p.did),
    profile: s.profile
      ? ({ $type: PROFILE_LEXICON, ...s.profile } satisfies ProfileRecord)
      : null,
    dismissedInvitations: s.dismissedInvitations.map((d) => ({
      channelID: d.channelID,
      seatID: d.seatID,
    })),
    theme: (s.preferences.theme as ThemeMode | undefined) ?? 'rounded',
  }
}

export const useAuthStore = create<AuthState>()(
  persist(
    (set) => ({
      client: null,
      storedKeyHex: null,
      indexerURL: '',
      relayPreset: 'local',
      customPkarrRelays: [],
      customIrohRelays: [],
      step: 'loading',
      error: null,
      approvalURL: null,
      myChannels: [],
      subscriptions: [],
      follows: [],
      handleFollows: [],
      profile: null,
      dismissedInvitations: [],
      myDidDht: null,
      feedSortOrder: 'newest',
      theme: 'rounded',
      settingsLoaded: false,
      locked: false,
      setClient: (client) => set({ client, step: 'connected', error: null }),
      setStep: (step) => set({ step, error: null }),
      setError: (error) => set({ error }),
      setStoredKeyHex: (hex) => set({ storedKeyHex: hex }),
      setIndexerURL: (url) => set({ indexerURL: url }),
      setRelays: (preset, pkarr, iroh) =>
        set({
          relayPreset: preset,
          customPkarrRelays: pkarr ?? [],
          customIrohRelays: iroh ?? [],
        }),
      setApprovalURL: (url) => set({ approvalURL: url }),
      setMyDidDht: (myDidDht) => set({ myDidDht }),
      setFeedSortOrder: (feedSortOrder) => set({ feedSortOrder }),
      applySettings: (settings) =>
        set({ ...fromSettings(settings), settingsLoaded: true }),
      setLocked: (locked) => set({ locked }),
      reset: () => {
        useFeedStore.getState().reset()
        usePinStore.getState().reset()
        useActionStore.getState().reset()
        set({
          client: null,
          storedKeyHex: null,
          step: 'loading',
          error: null,
          approvalURL: null,
          myChannels: [],
          subscriptions: [],
          follows: [],
          handleFollows: [],
          profile: null,
          dismissedInvitations: [],
          myDidDht: null,
          settingsLoaded: false,
          locked: false,
        })
      },
    }),
    {
      name: `sia-auth-${APP_KEY.slice(0, 16)}`,
      partialize: (state) => ({
        storedKeyHex: state.storedKeyHex,
        indexerURL: state.indexerURL,
        relayPreset: state.relayPreset,
        customPkarrRelays: state.customPkarrRelays,
        customIrohRelays: state.customIrohRelays,
        myDidDht: state.myDidDht,
        feedSortOrder: state.feedSortOrder,
      }),
    },
  ),
)
