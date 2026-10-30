export const CHANNEL_MANIFEST_VERSION = 1
export const SUBSCRIPTIONS_VERSION = 1

// Visual theme — a named style bundle synced identity-wide via the settings
// record. 'rounded' is the gentle-radius default; 'corners' squares everything
// off. Lives in core so both the store and the settings serializer can name it.
export type ThemeMode = 'rounded' | 'corners'

export type ItemType = 'text' | 'image' | 'audio' | 'video' | 'file' | 'app'

export type AttachmentRef = {
  url: string
  mimeType: string
  filename?: string
  byteSize: number
  // CIDv1 (raw codec, SHA-256) of the plaintext bytes. Optional for
  // back-compat with manifests written before this field existed; legacy
  // items still resolve via url.
  contentHash?: string
  // The publisher's Sia object ID. Each attachment is its own pinned
  // object; the orphan sweep needs this to keep the bytes alive in the
  // publisher's known set, and the repack runner uses it as the scope
  // ref. Optional for back-compat — legacy attachments resolve via
  // sharedObject(url).id().
  objectID?: string
}

// Pre-AttachmentRef-shape posts (slice 1, before url/mimeType were
// guaranteed) can arrive in manifests as bare strings or objects
// missing required fields. Anything that walks attachments has to
// gate on this — otherwise sharedObject(undefined) crashes the WASM
// bridge and the renderer / sweep / repack all bail.
export function isValidAttachment(a: unknown): a is AttachmentRef {
  return (
    typeof a === 'object' &&
    a !== null &&
    typeof (a as { url?: unknown }).url === 'string' &&
    typeof (a as { mimeType?: unknown }).mimeType === 'string'
  )
}

// A mention of a person, embedded in a facet feature. The DID is the canonical
// identity anchor (a non-unique @-name can't be resolved back to a person, so
// the DID has to travel with the mention). `handle` is a cached convenience for
// navigation/display fallback — same pattern as SubscriptionRef caching the
// handle beside the DID. The name the reader SEES is the literal body text under
// the facet's range (a snapshot of what the author picked), not re-resolved.
export type MentionFeature = {
  $type: 'pin.mention'
  did: string
  handle?: string
}

// A facet feature — a typed annotation over a byte range. A union of one member
// today; forward-compat for pin.itemLink / pin.tag / etc. Clients ignore
// feature types they don't understand.
export type FacetFeature = MentionFeature

// Bluesky-style facet: a byte range over an item's plaintext body carrying one
// or more features. Reach-independent (a mention stores a DID regardless of how
// far out the author found the person). Offsets are UTF-8 byte indices
// (TextEncoder), the Bluesky convention, so multibyte/emoji bodies stay correct.
export type Facet = {
  index: { byteStart: number; byteEnd: number }
  features: FacetFeature[]
}

export type ItemRef = {
  id: string
  itemURL: string
  type: ItemType
  title: string
  summary?: string
  publishedAt: string
  mimeType: string
  byteSize: number
  durationMs?: number
  filename?: string
  attachments?: AttachmentRef[]
  // Bluesky-style annotations over the plaintext body — mentions today,
  // pin.itemLink / pin.tag later. Optional: absent on posts written before
  // facets existed and on posts with no mentions.
  facets?: Facet[]
  // See AttachmentRef.contentHash. Stable across repack (which rewrites
  // id + itemURL but preserves plaintext bytes) and across encryption
  // regime changes.
  contentHash?: string
  // ISO 8601 timestamp of the most recent edit. Absent on original
  // publishes; set by editPost. publishedAt is preserved across edits
  // so chronology doesn't change; editedAt is the honest signal that
  // the post drifted from what readers may have pinned.
  editedAt?: string
}

// A channel image reference (avatar or cover banner). itemURL carries the
// Sia per-object key in its fragment; mimeType is stored because Sia
// metadata-via-share is publisher-private cross-account, so the reader needs
// it to render; contentHash is the CIDv1 cache key (stable across repack).
// A portal to a post published somewhere else, circulated in one of this
// identity's channels.
//
// A reference, never a copy. What a reader sees is whatever the source author
// currently publishes, so an edit shows through — and a retraction shows through
// as a gap. That asymmetry is deliberate: continuing to KEEP something its author
// pulled is what a library is for, continuing to BROADCAST it is not.
//
// Addressed by (didDht, channelID, publishedAt) — this codebase's logical-post
// identity, preserved across edits, the same pair drift detection and the
// engagement subject key on. Carries no K and no objectID because it carries no
// bytes: the read capability comes from the source author's own directory, which
// is what makes a repost revocable by the person reposted.
export type RepostRef = {
  didDht: string
  channelID: string
  publishedAt: string
  // When it was circulated here — what it sorts by in THIS channel, as distinct
  // from the original's own publishedAt.
  repostedAt: string
  // The source channel's name as it read when this was made. A display cache so a
  // row renders before the portal resolves; never preferred over a live resolve.
  cachedName?: string
  // Which COMMENT on that post this circulates, when it circulates a comment
  // rather than the post. A struct rather than two optional fields, so "names a
  // comment" is one fact the type holds instead of two that could disagree.
  comment?: CommentPortal
}

// Which comment a portal circulates, by the pair that IS its identity — who wrote
// it and when. Never a coordinate the host assigns, which is what makes
// re-including a removed comment restore it at the same address, and a portal to
// one retryable where a portal to a retracted post is permanent.
export type CommentPortal = {
  actor: string
  createdAt: string
}

// What a portal points at, with nothing about this copy of it. What makes two
// portals the same, and what removing one names — one type so the two cannot
// disagree, which is where a comment portal would first have bitten: removing a
// comment's would otherwise have taken its post's with it.
export type PortalAddress = {
  didDht: string
  channelID: string
  publishedAt: string
  comment?: CommentPortal
}

export type ChannelImage = {
  itemURL: string
  mimeType: string
  contentHash?: string
  // Plaintext byte size, for the storage-cost tooltip sum when a channel is
  // pinned and the MyStorage channel-chip rollup. Optional for back-compat —
  // legacy channel images predate the field and are omitted from those sums.
  byteSize?: number
}

// Whether a channel is publicly followable. Obscure channels are
// Watch-only: subscribers save (handle, channelID, K) locally; nothing
// public ties the follower to the channel. Public channels can be
// followed via a dev.sia.pin.subscription stand-off record under the
// follower's repo. A secret channel is readable by the people its author
// invites and nobody else: it is in no directory, and its objects carry no
// read key, so holding its K finds it and reads nothing. Set at creation.
export type ChannelVisibility = 'public' | 'private' | 'secret'

export type ChannelManifest = {
  version: typeof CHANNEL_MANIFEST_VERSION
  name: string
  description: string
  authorPubkey: string
  // Legacy atproto author DID. No longer written (channels left atproto in
  // Phase D step 6); still read off pre-cutover manifests. Optional.
  authorATProtoDID?: string
  // The author's self-sovereign did:dht (Phase D) — the iroh-world author
  // identity that replaced authorATProtoDID. Lets a viewer resolve the author's
  // identity-doc and build a channel-follow edge without atproto. Optional on
  // manifests written before the field existed.
  authorDidDht?: string
  publishedAt: string
  // Absent on manifests written before this field existed; readers treat
  // missing as not public (the safer default — Follow is opt-in).
  visibility?: ChannelVisibility
  // avatar = round channel image; cover = wide banner. (Both optional; the
  // header falls back to a hash-derived mark / gradient when absent.)
  avatar?: ChannelImage
  cover?: ChannelImage
  language?: string
  // Whether this channel takes comments. Here rather than in settings because a
  // READER needs it — it decides whether a post offers somewhere to reply, and a
  // reader holds the manifest and nothing else of the author's. Turning them on
  // is therefore an ordinary channel edit, published the way a rename is.
  //
  // Absent reads as OFF, so every channel that existed before the field is one
  // with comments off: the calm shape stays available rather than contradicted.
  comments?: boolean
  // Whether this channel has published its conversations; a reader reads the
  // conversations pointer only when this says so. Written by the Curator's
  // own-manifest commit alone. Absent reads as none.
  conversations?: boolean
  items: ItemRef[]
  // Posts from elsewhere this channel circulates. A sibling array rather than a
  // variant of ItemRef: a portal has none of what an item is made of (no itemURL,
  // no type, no bytes), and widening ItemRef would loosen the one type every
  // manifest transform depends on being complete.
  reposts?: RepostRef[]
}

export type SubscriptionRef = {
  // The author's atproto handle — legacy/transition identifier, used for
  // display + JetStream + the atproto read-fallback. Empty ('') for a
  // subscription made from a did:dht subscribe URL (which carries no handle).
  authorHandle: string
  authorDID: string
  // The author's self-sovereign did:dht identity (Phase D). Present when the
  // subscription came from a `pin://<did:dht>#k=…` URL; the stable, atproto-free
  // way to resolve the author's identity-doc. Absent on legacy handle subs.
  didDht?: string
  channelID: string // base32(sha256(K)).slice(0,16); ATProto rkey
  channelKey: string
  label?: string
  cachedName?: string
  addedAt: string
}

// A public follow of a single channel — the atproto-free replacement for a
// dev.sia.pin.subscription record (Phase D step 6). Points via the author's
// did:dht (their self-sovereign identity) + the channelID; carries NO K (it's
// a public discovery edge). A resolver takes didDht → the author's identity-doc
// → looks up channelID in advertisedChannels → gets K there (public channels
// advertise their K; obscure channels aren't advertised, so following one stays
// an opaque, correctly-unreadable pointer). `name` is a display cache so a row
// renders without a resolve.
export type FollowEdge = {
  didDht: string
  channelID: string
  name?: string
}

export type OwnedChannel = {
  channelID: string
  channelKey: string
  name: string
  createdAt: string
  // Set at creation and sticky thereafter, like channelID and channelKey — a
  // public channel can't be retroactively obscured, so this is a fact about the
  // channel rather than a setting. Recorded here so the identity publisher can
  // tell public from secret without opening the manifest.
  //
  // ABSENT MEANS UNKNOWN, AND UNKNOWN MUST NOT BE ADVERTISED: channels created
  // before this field existed carry no value, and guessing 'public' would
  // enumerate a channel that is not in the directory — the one thing that must
  // never happen. It backfills the next time the channel is edited.
  visibility?: ChannelVisibility
  // Whether this public channel is advertised in your identity-doc (shows under
  // "Voices"). Undefined = advertised — the default, "claimed at birth". Set
  // false by Unclaim. Secret channels are never advertised regardless.
  advertised?: boolean
  // Whether this channel's posts appear in your profile's feed. Undefined = yes.
  //
  // Distinct from `advertised`, which decides whether the channel is in your
  // directory at all: a channel can be findable and followable while its posts
  // stay off the page that stands for you. A link dump, or work you'd rather not
  // interleave with everything else.
  //
  // Absent reads as YES, the opposite of `visibility` and for the opposite
  // reason. There the safe direction is refusing to enumerate an obscure
  // channel; here it is a channel you already advertise showing posts you
  // already publish, so channels made before this existed keep behaving as
  // their authors have seen them behave. Unlike `visibility` it is not sticky —
  // nothing cryptographic depends on it, so it can be changed at any time.
  showOnProfile?: boolean
}

export type Subscriptions = {
  version: typeof SUBSCRIPTIONS_VERSION
  subscribed: SubscriptionRef[]
}
