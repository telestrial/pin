// Test harness helpers for integration tests. Pulls in production stores
// (zustand) and the Phase 3 fakes; safe to import from a test body but
// NOT from a vi.mock factory (the factory would race the production
// modules it's replacing). See fakeModules.ts for the lean mock side.

import {
  own_channel_writes,
  pin_record_write,
} from '../../crates/pin-core/pkg/pin_core.js'
import {
  appendItemToChannel,
  buildItemRef,
  deletePublishedItem,
  editItem,
} from '../core/channels'
import type {
  ChannelManifest,
  ItemRef,
  RepostRef,
  SubscriptionRef,
} from '../core/types'
import type { Settings } from '../lib/api'
import {
  commitChannelManifest,
  makeLocatorReader,
  resolveChannelViaLocator,
} from '../lib/channelLocator'
import { useAuthStore } from '../stores/auth'
import { useComposeStore } from '../stores/compose'
import { useFeedStore } from '../stores/feed'
import { useModerationStore } from '../stores/moderation'
import { usePendingStore } from '../stores/pending'
import { type PinnedItemRef, usePinStore } from '../stores/pin'
import { useReadingStore } from '../stores/reading'
import { useToastStore } from '../stores/toast'
import { useVisitedStore } from '../stores/visited'
import {
  type CreatedChannel,
  createChannel,
  newChannelKey,
} from './createChannel'
import {
  didOfSync,
  fakeDocStore,
  fakeUnansweredKeys,
  setCurrentWorld,
} from './fakeModules'
import { createFakeWorld, FakeSiaClient, type FakeWorld } from './fakeSia'

// A real-shaped AppKey hex (64 chars), because it's an HKDF input rather than an opaque
// label. For a test with no account in it. An ACCOUNT has its own — see `createAccount` —
// because every channel object is signed by its author's did and checked against the did a
// reader names, so two people in a test have to be two identities.
export const FAKE_APP_KEY_HEX = 'a1'.repeat(32)

/** A real-shaped AppKey for an account, derived from its label so a test reproduces. */
export function appKeyFor(label: string): string {
  // FNV-1a, stepped once per byte. Deterministic and distinct per label is all a test
  // needs here; nothing about it has to resist anyone.
  let h = 2166136261
  let out = ''
  for (let i = 0; i < 32; i++) {
    for (const c of `${i}:pin:fake-account:${label}`) {
      h ^= c.charCodeAt(0)
      h = Math.imul(h, 16777619) >>> 0
    }
    out += (h & 0xff).toString(16).padStart(2, '0')
  }
  return out
}

export type FakeAccount = {
  // The Sia surface the app talks to. Tests that need to assert on storage
  // directly (scope contents, byte totals) go through this too — there is no
  // lower layer to reach for, because the real one is Rust.
  client: FakeSiaClient
  // did/handle are test bookkeeping: the labels an account is filed under in the fake
  // world, which predate identities being did:dht.
  did: string
  handle: string
  // The account's own identity, as the app derives it: everything it publishes is sealed
  // as this AppKey's author and signed by this did.
  appKeyHex: string
  didDht: string
}

export type FakeApp = {
  world: FakeWorld
  createAccount: (params: {
    did: string
    handle: string
    maxPinned?: number
  }) => FakeAccount
}

export function createFakeApp(): FakeApp {
  const world = createFakeWorld()
  setCurrentWorld(world)
  return {
    world,
    createAccount: ({ did, handle, maxPinned }) => {
      if (maxPinned !== undefined) world.accountMax.set(did, maxPinned)
      world.handles.set(did, handle)
      const appKeyHex = appKeyFor(did)
      return {
        client: new FakeSiaClient(did, world),
        did,
        handle,
        appKeyHex,
        didDht: didOfSync(appKeyHex),
      }
    },
  }
}

export function resetAllStores(): void {
  useAuthStore.getState().reset()
  useFeedStore.getState().reset()
  usePinStore.getState().reset()
  useComposeStore.getState().disarm()
  useToastStore.setState({ toasts: [] })
  useReadingStore.setState({ channels: null })
  useModerationStore.setState({ moderation: null })
  usePendingStore.setState({ commands: [] })
  useVisitedStore.setState({ channels: {} })
  // The persist middleware re-reads localStorage on rehydrate; nuke it
  // so the next test starts genuinely clean.
  localStorage.clear()
  setCurrentWorld(null)
  fakeUnansweredKeys.clear()
}

// ---------------------------------------------------------------------------
// Settings, through the Curator's API.
//
// Settings are the Curator's: a command writes them and a read assembles them, and the
// app's store is only a view of the last answer. A test that changes settings therefore
// mocks `../lib/api` with `fakeApiModule` (and `../lib/docs` with `fakeDocsModule`),
// opens the fake doc as its account and marks it restored, as the boot restore does —
// then seeds and reads settings through the same commands and read the app uses.
// ---------------------------------------------------------------------------

/** Open the fake doc as `account` and mark it restored, so settings read and commands
 *  run. */
export async function restoredAs(account: FakeAccount): Promise<void> {
  const { openDocs } = await import('../lib/docs')
  await openDocs(account.appKeyHex)
  const { command } = await import('../lib/api')
  await command({ verb: 'mark-restored' })
}

/** `restoredAs`, then keep the app's store current with the Curator's settings the way
 *  the running app does (`keepSettingsCurrent`). Resolves once the first answer is in the
 *  store; returns what stops it. */
export async function settingsFromCurator(
  account: FakeAccount,
): Promise<() => void> {
  await restoredAs(account)
  const { keepSettingsCurrent } = await import('../lib/hooks/useSettings')
  useAuthStore.setState({ settingsLoaded: false })
  const stop = keepSettingsCurrent(account.appKeyHex)
  for (let i = 0; i < 200 && !useAuthStore.getState().settingsLoaded; i++)
    await new Promise((r) => setTimeout(r, 5))
  if (!useAuthStore.getState().settingsLoaded)
    throw new Error('settings never loaded')
  return stop
}

/** A pin the Curator holds, as its pending loop leaves the record — this tier runs no
 *  pending loop. The fake doc must be open as the account (`restoredAs`). */
export async function holdPin(
  account: FakeAccount,
  record: PinnedItemRef,
): Promise<void> {
  const w = JSON.parse(
    pin_record_write(account.appKeyHex, JSON.stringify(record)),
  ) as { collection: string; rkey: string; value: string }
  const { putRecord } = await import('../lib/docs')
  await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))
}

/** `restoredAs`, then keep the app's pin store current with the Curator's pins the way the
 *  running app does (`keepPinsCurrent`). Returns what stops it. */
export async function pinsFromCurator(
  account: FakeAccount,
): Promise<() => void> {
  await restoredAs(account)
  const { keepPinsCurrent } = await import('../lib/hooks/usePins')
  return keepPinsCurrent(account.appKeyHex)
}

/** This identity's settings, as the Curator answers them now. */
export async function heldSettings(): Promise<Settings> {
  const { read } = await import('../lib/api')
  const answer = await read({ read: 'settings' })
  if (!answer.ok) throw new Error(`settings: ${answer.error?.message}`)
  return answer.ok
}

// The channel's current published manifest, read back off its locator (the
// same path a reader uses). Helpers read-modify-write against this instead of
// threading the manifest through the test.
export async function loadChannelManifest(
  author: FakeAccount,
  channel: { channelKey: string },
): Promise<ChannelManifest> {
  const manifest = await resolveChannelViaLocator(
    channel.channelKey,
    author.didDht,
  )
  if (!manifest) throw new Error('channel locator not resolvable')
  return manifest
}

/** A portal in an author's channel, as the Curator leaves it once a repost is committed:
 *  the manifest with the portal first among its reposts, committed through the locator.
 *  Setup for int tests, which run no pending loop. */
export async function circulateInChannel(
  author: FakeAccount,
  channel: { channelKey: string },
  repost: RepostRef,
): Promise<ChannelManifest> {
  const current = await loadChannelManifest(author, channel)
  const manifest = {
    ...current,
    reposts: [repost, ...(current.reposts ?? [])],
  }
  await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)
  return manifest
}

/** The pending commands the fake doc holds, as the Curator's pending loop would find them. */
export function pendingWork(): Record<string, unknown>[] {
  return [...fakeDocStore.entries()]
    .filter(([k]) => k.startsWith('pending/'))
    .map(
      ([, v]) =>
        JSON.parse(new TextDecoder().decode(v as Uint8Array)).work as Record<
          string,
          unknown
        >,
    )
}

// Convenience: author publishes a text post through the real locator write path
// (upload bytes → append to manifest → commit locator). Setup for int tests.
export async function publishTextPost(
  author: FakeAccount,
  channel: { channelID: string; channelKey: string },
  body: string,
): Promise<ItemRef> {
  const client = author.client
  const bytes = new TextEncoder().encode(body)
  const uploaded = await client.uploadItem(bytes)
  const item = await buildItemRef(uploaded, {
    type: 'text',
    title: '',
    summary: body,
    mimeType: 'text/markdown',
    bytes,
  })
  const current = await loadChannelManifest(author, channel)
  const manifest = await appendItemToChannel(current, item)
  await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)
  return item
}

// Convenience: author edits an existing text post in place. Uploads new bytes,
// swaps the manifest entry (preserving publishedAt), stamps editedAt, commits.
export async function editTextPost(
  author: FakeAccount,
  channel: { channelID: string; channelKey: string },
  oldItemID: string,
  newBody: string,
): Promise<ItemRef> {
  const client = author.client
  const bytes = new TextEncoder().encode(newBody)
  const uploaded = await client.uploadItem(bytes)
  const built = await buildItemRef(uploaded, {
    type: 'text',
    title: '',
    summary: newBody,
    mimeType: 'text/markdown',
    bytes,
  })
  const newItem: ItemRef = { ...built, editedAt: new Date().toISOString() }
  const current = await loadChannelManifest(author, channel)
  const { manifest, item } = await editItem(current, oldItemID, newItem)
  await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)
  return item
}

// Convenience: author creates a channel and commits its locator.
// Convenience: author takes a post out of their channel and commits the manifest. The
// author's side of a delete as a reader sees it — the post gone from the channel — with
// none of the rest (endorsements, reposts, bytes), which is the Curator's pending loop and
// tested there.
export async function retractTextPost(
  author: FakeAccount,
  channel: { channelID: string; channelKey: string },
  itemID: string,
): Promise<void> {
  const current = await loadChannelManifest(author, channel)
  const { manifest } = await deletePublishedItem(current, itemID)
  await commitChannelManifest(author.appKeyHex, channel.channelKey, manifest)
}

/** Make the channel under this key one of `account`'s own — owned, watched and, unless
 *  secret, followed — as the Curator's create-channel loop does once its manifest is
 *  committed, by the same rule (`own_channel_writes`). */
export async function recordOwnChannel(
  account: FakeAccount,
  channel: {
    channelKey: string
    name: string
    visibility?: 'public' | 'private' | 'secret'
    showOnProfile?: boolean
  },
): Promise<string> {
  const { putRecord } = await import('../lib/docs')
  const { channelID, writes } = JSON.parse(
    own_channel_writes(
      account.appKeyHex,
      channel.channelKey,
      channel.name,
      channel.visibility ?? 'public',
      channel.showOnProfile ?? true,
      new Date().toISOString(),
    ),
  ) as {
    channelID: string
    writes: { collection: string; rkey: string; value: string }[]
  }
  for (const w of writes)
    await putRecord(w.collection, w.rkey, new TextEncoder().encode(w.value))
  return channelID
}

export async function authorCreateChannel(
  author: FakeAccount,
  args: { name: string; description?: string } = { name: 'Channel' },
): Promise<CreatedChannel> {
  const client = author.client
  const created = await createChannel(client, {
    channelKey: await newChannelKey(),
    name: args.name,
    description: args.description ?? '',
  })
  await commitChannelManifest(
    author.appKeyHex,
    created.channelKey,
    created.manifest,
  )
  return created
}

export function mountAs(
  account: FakeAccount,
  options: {
    subscriptions?: SubscriptionRef[]
    myChannels?: Array<{
      channelID: string
      channelKey: string
      name: string
      createdAt?: string
    }>
  } = {},
): void {
  useAuthStore.setState({
    client: account.client,
    storedKeyHex: account.appKeyHex,
    myDidDht: account.didDht,
    indexerURL: 'https://indexer.fake',
    step: 'connected',
    subscriptions: options.subscriptions ?? [],
    myChannels: (options.myChannels ?? []).map((c) => ({
      ...c,
      createdAt: c.createdAt ?? new Date().toISOString(),
    })),
    settingsLoaded: true,
    error: null,
  })
  // Reads go through the locator (pkarr → Sia), matching what App's
  // useChannelReader injects in production — so a subscriber's feed reads the
  // channel the author committed to the locator.
  useFeedStore.getState().setChannelReader(makeLocatorReader())
}
