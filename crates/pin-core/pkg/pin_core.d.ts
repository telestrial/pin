/* tslint:disable */
/* eslint-disable */
/**
 * The `ReadableStreamType` enum.
 *
 * *This API requires the following crate features to be activated: `ReadableStreamType`*
 */

export type ReadableStreamType = "bytes";

export class IntoUnderlyingByteSource {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    cancel(): void;
    pull(controller: ReadableByteStreamController): Promise<any>;
    start(controller: ReadableByteStreamController): void;
    readonly autoAllocateChunkSize: number;
    readonly type: ReadableStreamType;
}

export class IntoUnderlyingSink {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    abort(reason: any): Promise<any>;
    close(): Promise<any>;
    write(chunk: any): Promise<any>;
}

export class IntoUnderlyingSource {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    cancel(): void;
    pull(controller: ReadableStreamDefaultController): Promise<any>;
}

/**
 * Approve a standing request to read one of this identity's private channels, seating its
 * asker. Answers with the seating as JSON.
 */
export function access_approve(app_key_hex: string, channel_key: Uint8Array, did: string, now_iso: string): Promise<string>;

/**
 * Deny a standing request to read one of this identity's private channels.
 */
export function access_deny(app_key_hex: string, channel_id: string, did: string): Promise<void>;

/**
 * Ask to read a private channel, or withdraw the request, as this identity — answering
 * with the signed request as JSON. The Curator's deliver loop knocks it to `author`.
 */
export function access_request(app_key_hex: string, channel_key: Uint8Array, author: string, withdrawn: boolean, now_iso: string): Promise<string>;

/**
 * The collections Activity is derived from, as a JSON array — what a page watches to
 * know when to read itself again. From Rust so the list cannot drift from what
 * `activity_page` reads.
 */
export function activity_collections(): string;

/**
 * Mark what a page of Activity showed as seen. `items_json` is that page's items, as
 * `activity_page` gave them. Answers how many per-instance marks moved.
 */
export function activity_mark_shown(items_json: string): Promise<number>;

/**
 * One page of this identity's Activity, newest first, as JSON (`ActivityPage`): the items
 * from `offset`, at most `limit` of them, and the total and unread counts across the whole
 * list. A `limit` of zero answers the counts alone.
 */
export function activity_page(app_key_hex: string, offset: number, limit: number): Promise<string>;

/**
 * Ask the identity and deliver loops to run now — after a gesture's record was deleted some
 * way other than `withdraw_gesture`, as the web's withdrawal ledger retries one.
 */
export function ask_delivery_and_directory(): void;

/**
 * Who follows a private channel, read from its published tallies and checked: the
 * follower list a member is shown, and what in it did not hold up. JSON, or `undefined`
 * when no tallies are published.
 *
 * `viewer` is this identity's did when it follows the channel, so it expects to be listed.
 */
export function channel_audit_followers(channel_key: Uint8Array, author: string, app_key_hex?: string | null, viewer?: string | null): Promise<string | undefined>;

/**
 * The checks `channel_audit_followers` makes, over tallies already opened and the count
 * already read from their head. Pure: for the integration tier, whose fakes hold no
 * member's key to open a body with.
 */
export function channel_check_followers(channel_id: string, head: number | null | undefined, tallies_json: string, viewer?: string | null): string;

/**
 * The namespace ids of every channel doc currently open. Lets the app avoid
 * re-importing one it already holds, and gives the Curate page something to show.
 */
export function channel_doc_namespaces(): any;

/**
 * Download and open a channel's conversations at a URL already resolved for it.
 */
export function channel_fetch_conversations(channel_key: Uint8Array, author: string, item_url: string, app_key_hex?: string | null): Promise<string>;

/**
 * A channel's follower count from the head of its tallies at a URL already resolved for
 * it, or `undefined` when they carry none — every channel's but a private one's.
 */
export function channel_fetch_follower_count(channel_key: Uint8Array, author: string, item_url: string): Promise<number | undefined>;

/**
 * Download and open a channel's tallies at a URL already resolved for it. Returns the
 * subject-to-tally map as JSON.
 */
export function channel_fetch_tallies(channel_key: Uint8Array, author: string, item_url: string, app_key_hex?: string | null): Promise<string>;

/**
 * A channel's public identifier, derived from its key. Pin's own format (a truncated
 * SHA-256 in a specific base32 alphabet), so it is derived in one place rather than
 * independently on each side — two sides disagreeing would name the same channel
 * differently and never find each other's.
 */
export function channel_id(channel_key: Uint8Array): string;

/**
 * Open a sealed object of a given kind with K. The integration tier's fakes read the
 * channel's counts and words through this, so they check kind as the real fetches do.
 */
export function channel_open(channel_key: Uint8Array, kind: string, author: string, blob: string): string;

/**
 * Open a sealed manifest blob with K — the path a CACHED copy takes, so that a cached
 * read and a fresh resolve decode identically, with what this tab holds for a manifest
 * whose head carries no read key.
 */
export function channel_open_blob(channel_key: Uint8Array, author: string, blob: string, app_key_hex?: string | null): Promise<string>;

/**
 * A tallies blob's follower count, from its head alone, or `undefined` when it carries
 * none. Pure: for a blob already in hand.
 */
export function channel_open_follower_count(channel_key: Uint8Array, author: string, blob: string): number | undefined;

/**
 * The profile a sealed manifest blob shows to somebody holding only K, or `undefined` when
 * its tier keeps the profile under the content key. Pure: for a blob already in hand.
 */
export function channel_open_profile(channel_key: Uint8Array, author: string, blob: string): string | undefined;

/**
 * Seal a manifest as its author, upload it, and publish the pointer. Returns
 * `Published` as JSON — the caller needs the object id to reclaim the generation it
 * superseded, and the blob to record the same bytes in the doc.
 */
export function channel_publish(app_key_hex: string, channel_key: Uint8Array, manifest_json: string): Promise<string>;

/**
 * Re-sign a channel's current pointer to refresh its TTL, without minting a new object.
 */
export function channel_republish_pointer(channel_key: Uint8Array, item_url: string): Promise<void>;

/**
 * Read a channel from K alone. `undefined` when the locator resolves to nothing, which
 * is ordinary — unpublished, or aged off the DHT.
 *
 * `author` is the channel's did:dht; the manifest must be signed by it. `app_key_hex`
 * opens a manifest with no read key in its head: as its author when this identity wrote
 * it, or with a key climbed to as a member, which the open doc holds.
 */
export function channel_resolve(channel_key: Uint8Array, author: string, app_key_hex?: string | null): Promise<string | undefined>;

/**
 * Where a channel's tallies currently are, without fetching them.
 *
 * Exposed apart from the fetch, unlike the manifest's composed `channel_resolve`,
 * because for tallies the split IS the point: the URL is a content address, so a caller
 * holding the one it last read learns from this alone that the counts haven't moved and
 * skips the download.
 */
export function channel_resolve_conversations_url(channel_key: Uint8Array): Promise<string | undefined>;

/**
 * What a channel's page shows to somebody holding only K: its profile JSON, or `undefined`
 * when nothing is published or the channel shows no page to non-members.
 */
export function channel_resolve_profile(channel_key: Uint8Array, author: string): Promise<string | undefined>;

export function channel_resolve_tallies_url(channel_key: Uint8Array): Promise<string | undefined>;

/**
 * Seal a payload as a channel's author would, with nothing uploaded. The integration
 * tier's fakes publish through this, so what they put in the fake world is the real
 * format rather than a lookalike.
 */
export function channel_seal(app_key_hex: string, channel_key: Uint8Array, kind: string, payload_json: string): string;

/**
 * Seal a channel's tallies as its author would, with `followers` in the head and the body
 * for members only when it is given — a private channel's tallies — and the public way
 * when it is not. For the integration tier's fakes, as `channel_seal` is.
 */
export function channel_seal_tallies(app_key_hex: string, channel_key: Uint8Array, payload_json: string, followers?: number | null): string;

/**
 * The collection holding the comments this identity has written.
 */
export function comment_collection(): string;

/**
 * The collection naming the Sia objects a comment's files were uploaded as.
 *
 * Written here, swept by the Curator: the composer is where the bytes go up and so is the
 * only place that learns the object ids, and reclaiming them is credential-bound work that
 * belongs with the rest of the Curator's housekeeping.
 */
export function comment_files_collection(): string;

/**
 * Where one of this identity's own comments lives, by the subject it is about and its own
 * id.
 */
export function comment_rkey(subject: string, comment_id: string): string;

/**
 * The collection saying which of this identity's comments get published sealed.
 *
 * Written here and read by the publish loop, which is why the name comes from Rust: the
 * composer knows the subject channel's visibility and the loop knows how to seal, and a
 * collection spelled twice would have one side marking where the other never looks.
 */
export function comment_seal_collection(): string;

/**
 * A comment's own identity: a hash over who wrote it and when.
 *
 * Derived from the record rather than from where a host publishes it, so nobody can
 * reassign it and orphan the engagement on it. Exposed because the frontend addresses a
 * comment it just wrote and has to reach the same address the Curator will.
 */
export function comment_subject(actor: string, created_at: string): string;

/**
 * Choose the relays before anything that reaches the network is built.
 *
 * Sets `pin_pkarr`'s fan-out as a side effect, so the two legs cannot be configured
 * out of step with one another.
 */
export function configure_relays(pkarr: string[], iroh: string[]): void;

/**
 * A plaintext content fingerprint (CIDv1, raw codec, SHA-256).
 *
 * Uploads already carry their own hash back from `pin-sia`, so nothing in the
 * production path calls this — it exists for bytes the app holds without having just
 * uploaded them, which today means the integration tier's fake client.
 */
export function content_hash(bytes: Uint8Array): string;

/**
 * The collection the content keys this identity climbed to live in, one per channel and
 * epoch. A write here is a members-only channel becoming readable.
 */
export function content_key_collection(): string;

/**
 * Open a base64 blob sealed under a channel key. The plaintext is UTF-8 (a manifest's
 * JSON), so this returns it as a string.
 */
export function decrypt_for_channel(key: Uint8Array, blob_b64: string): string;

/**
 * Open a padded settings blob, returning the payload with the padding stripped.
 */
export function decrypt_settings(key: Uint8Array, blob_b64: string): string;

/**
 * Delete a record from a channel doc (author side).
 */
export function delete_channel_record(ns_id: string, collection: string, rkey: string): Promise<void>;

/**
 * Delete a record (tombstone).
 */
export function delete_record(collection: string, rkey: string): Promise<void>;

/**
 * A channel's iroh-docs namespace seed (AppKey-derived — the write capability stays
 * with the author).
 */
export function derive_channel_doc_seed(app_key: Uint8Array, channel_id: string): Uint8Array;

/**
 * The pkarr seed for a channel's read-DocTicket record, from its content key C.
 */
export function derive_channel_doc_ticket_seed(content_key: Uint8Array): Uint8Array;

/**
 * A channel's pkarr locator seed, from its channel key K.
 */
export function derive_channel_locator_seed(channel_key: Uint8Array): Uint8Array;

/**
 * The identity's did:dht ed25519 seed — the same value `identity.rs` derives.
 */
export function derive_did_dht_seed(app_key: Uint8Array): Uint8Array;

/**
 * Pin-record encryption key.
 */
export function derive_pinned_key(app_key: Uint8Array): Uint8Array;

/**
 * Publish-state encryption key.
 */
export function derive_published_key(app_key: Uint8Array): Uint8Array;

/**
 * The pkarr seed for one instance's rendezvous entry.
 */
export function derive_rendezvous_instance_seed(rendezvous_seed: Uint8Array, instance_id: string): Uint8Array;

/**
 * The pkarr seed for your instance-rendezvous directory.
 */
export function derive_rendezvous_seed(app_key: Uint8Array): Uint8Array;

/**
 * Settings-record encryption key.
 */
export function derive_settings_key(app_key: Uint8Array): Uint8Array;

/**
 * The pkarr seed for your settings-snapshot pointer.
 */
export function derive_settings_locator_seed(app_key: Uint8Array): Uint8Array;

/**
 * Sia whole-doc snapshot encryption key.
 */
export function derive_snapshot_key(app_key: Uint8Array): Uint8Array;

/**
 * The collection holding what this identity knows about other identities — their
 * profile, where to reach them, the channels they advertise and who they point at.
 *
 * The rkey is the other identity's `did:dht` verbatim, so there is no builder to spell
 * twice. The collection name still comes from Rust for the reason `tally_rkey` does: the
 * crawl writes these records and the frontend reads them, and an address spelled twice
 * would have one side writing where the other never looks.
 */
export function directory_collection(): string;

/**
 * How many identities one discovery pass will read. Exported so a simulation reports
 * against the value that actually ships rather than one written down beside it.
 */
export function discovery_budget(): number;

/**
 * Who the crawl should read next, in order.
 *
 * Exported so the decision can be exercised over whole synthetic graphs rather than only
 * over hand-built cases: the frontier grows as records are recorded, so the questions
 * worth answering about it — does coverage converge, how many passes does a budget need,
 * does anybody starve — are about many passes rather than one call. This is the REAL
 * function the loop runs, not a copy of its rules in another language, which is the only
 * way the answers say anything about what ships.
 *
 * `held` is `{did: [dids they point at]}` — the edges alone, since that is all the order
 * depends on. `r0` is this identity's own graph, excluded from the result because the
 * engagement crawl reads exactly that set already.
 */
export function discovery_frontier(r0_json: string, held_json: string, requests_json: string): string;

/**
 * How many identities are kept in full, and so are in the refresh rotation.
 */
export function discovery_full_cap(): number;

/**
 * How much of that budget is reserved for re-reading identities already held.
 */
export function discovery_refresh_share(): number;

/**
 * Seal a UTF-8 string under a channel key, returning the base64 blob.
 */
export function encrypt_for_channel(key: Uint8Array, plaintext: string): string;

/**
 * Seal the settings payload, padded to a fixed size so its length carries nothing.
 */
export function encrypt_settings(key: Uint8Array, plaintext: string): string;

/**
 * The collection this identity's own endorsements live in.
 */
export function endorse_collection(): string;

/**
 * Where one endorsement of a COMMENT lives.
 *
 * Its own entry point because a comment's subject comes from a different derivation: a
 * post's is over `(channelID, publishedAt)`, a comment's is over `(actor, createdAt)`. The
 * kind and the keyspace are identical, so only the subject differs.
 */
export function endorse_comment_rkey(kind: string, actor: string, created_at: string): string;

/**
 * Make a gesture — like, pin, repost — on the item the frontend names, and ask delivery
 * and the directory to run now. Answers whether a record was written.
 */
export function endorse_gesture(app_key_hex: string, kind: string, item_json: string, reference: string | null | undefined, now: string): Promise<boolean>;

/**
 * Where one endorsement lives. Needed on its own as well as from `sign_endorsement`,
 * because withdrawing one addresses the record without producing another.
 */
export function endorse_rkey(kind: string, channel_id: string, published_at: string, attachment?: string | null): string;

/**
 * Whether an endorsement holds up: signed by the identity it claims, and consistent
 * with any coordinates it carries.
 *
 * Exposed so nothing verifies a record twice. Anything that displays a count from
 * records it did not write is asserting they are real, and a second implementation of
 * that check is a second chance to accept a forgery.
 */
export function endorsement_verify(record_json: string): void;

/**
 * The subject an endorsement of this item names — the hash a count is keyed by, so a
 * reader can find the aggregate for something it is displaying.
 *
 * `attachment` names one of the post's attachments by its content hash, in which case
 * the subject is that FILE's rather than the post's. Its count is separate on purpose:
 * keeping an attachment alive is not keeping the post alive, and counting a partial
 * custodian as a full one would overstate the redundancy the number reports.
 */
export function engagement_subject(channel_id: string, published_at: string, attachment?: string | null): string;

/**
 * A private channel's tallies as its author's Curator publishes them: a follow signed by
 * each of `follower_app_keys` (hex), folded, with the set beside the count. For the
 * integration tier, as `channel_seal` is — what it puts in a fake world is the real format.
 */
export function fold_channel_follows(author: string, channel_id: string, follower_app_keys: string[], now: string): string;

/**
 * Where this identity's follow of one subject lives — a channelID or a did.
 *
 * From Rust because the Curator is the only writer of these records and the frontend only
 * reads one, to tell whether a published count can have seen it yet; a second spelling of
 * the key would have it looking where nothing is ever written.
 */
export function follow_rkey(subject: string): string;

/**
 * The record a gesture would write over `held_json`, as the exact JSON to store, or
 * `undefined` when what is held already says the same — `endorse_gesture`'s rules apart
 * from any doc. For the integration tier, whose doc is a map.
 */
export function gesture_record(app_key_hex: string, kind: string, item_json: string, reference: string | null | undefined, held_json: string | null | undefined, now: string): string | undefined;

/**
 * Where a gesture on the item the frontend names lives in `endorse/`.
 */
export function gesture_rkey(kind: string, item_json: string): string;

/**
 * Read a record from a channel doc, or `undefined` if absent.
 *
 * Author-AGNOSTIC (`single_latest_per_key`, no author filter) — deliberately. On the
 * subscriber side the entry was written by the channel owner, whose `AuthorId` we
 * don't hold and would otherwise have to publish. Safe because the capability is
 * read-only for everyone but the owner: any entry at this key IS theirs. This is the
 * simplification the read-ticket choice buys.
 */
export function get_channel_record(ns_id: string, collection: string, rkey: string): Promise<Uint8Array | undefined>;

/**
 * Read a record's bytes, or `undefined` if absent.
 */
export function get_record(collection: string, rkey: string): Promise<Uint8Array | undefined>;

/**
 * Subscriber side: import a channel's read ticket and live-sync it. Returns the
 * namespace id. `on_event(nsID, kind, key)` fires per `LiveEvent` — structured
 * rather than one string so the frontend never parses a label, and the desktop's
 * Tauri-event payload carries the same three fields.
 *
 * Uses `import_and_subscribe`, which subscribes BEFORE starting sync — so the first
 * reconciliation's events can't be missed (the initial catch-up is exactly the one
 * we most want to see).
 */
export function import_channel_doc(ticket: string, on_event: Function): Promise<string>;

/**
 * Whether an object's Sia metadata says it is one of this identity's settings
 * snapshots.
 *
 * The Curator writes the tag and the frontend's restore reads it, so this is the
 * reader itself rather than the value it matches on — a field name is as load-bearing
 * as its value, and a second spelling in TypeScript would not error, it would simply
 * stop finding snapshots. See `pin_derive::is_snapshot_tag`.
 */
export function is_snapshot_tag(metadata: string): boolean;

/**
 * The collection the author's answers to requests live in.
 */
export function join_decision_collection(): string;

/**
 * The collection recording which of this identity's requests were turned down.
 */
export function join_denied_collection(): string;

/**
 * The collection the requests to read this identity's private channels live in.
 */
export function join_inbox_collection(): string;

/**
 * The collection this identity's own requests to read private channels live in.
 */
export function join_request_collection(): string;

/**
 * Every record in the doc, as `{collection, rkey}` pairs (JSON). Used to snapshot the
 * whole doc (docsMirror).
 *
 * The key is split HERE, by `pin_derive`'s `RecordKey`, rather than handed over raw
 * for the frontend to split — so this engine and the desktop's decompose keys with
 * one definition. Keys that aren't record keys are skipped: a whole-doc snapshot
 * shouldn't fail over one stray key.
 */
export function list_all(): Promise<string>;

/**
 * List the rkeys under a collection (entries whose key starts with `collection/`).
 * Returns a JS array of strings.
 */
export function list_records(collection: string): Promise<any>;

/**
 * Circulate somebody else's post in this channel, as a reference to it.
 */
export function manifest_add_repost(manifest_json: string, repost_json: string, now: string): string;

/**
 * Add a newly published item to the front of the channel.
 */
export function manifest_append_item(manifest_json: string, item_json: string, now: string): string;

/**
 * Shape an upload result and a draft into the item that goes in the manifest.
 */
export function manifest_build_item(uploaded_json: string, draft_json: string, now: string): string;

/**
 * Build the manifest a new channel starts life as.
 *
 * Images arrive already stored, as references inside the args — storing bytes needs a
 * connected Sia session, and which one that is differs by platform, so it stays with the
 * caller and this stays a pure build.
 */
export function manifest_create_channel(new_channel_json: string, now: string): string;

/**
 * Retract one item, returning the next manifest and the bytes nothing else references.
 */
export function manifest_delete_item(manifest_json: string, item_id: string, protected_object_ids: string[], now: string): string;

/**
 * Apply a patch to a channel's details, reporting the images it left behind.
 */
export function manifest_edit_channel(manifest_json: string, patch_json: string, now: string): string;

/**
 * Replace an item's content, keeping its place in the channel's chronology.
 */
export function manifest_edit_item(manifest_json: string, old_item_id: string, new_item_json: string, removed_attachment_object_ids: string[], now: string): string;

/**
 * Enumerate what a whole-channel retract leaves behind. `manifest_json` is empty when
 * the locator no longer resolves — a retract whose target is already gone still
 * succeeds, having nothing to enumerate.
 */
export function manifest_enumerate_retract(manifest_json: string, protected_object_ids: string[]): string;

/**
 * Retract a single attachment, leaving the post and its other files in place.
 */
export function manifest_remove_attachment(manifest_json: string, item_id: string, attachment_url: string, protected_object_ids: string[], now: string): string;

/**
 * Stop circulating something here. Nothing to reclaim: a portal never held bytes.
 *
 * Takes the whole address as JSON rather than its parts as arguments, because the address
 * now has an optional part — which comment, if it is a comment — and a signature that grows
 * an argument per tier is one every call site has to be revisited for.
 */
export function manifest_remove_repost(manifest_json: string, address_json: string, now: string): string;

/**
 * How many files a comment may carry. Exposed for the same reason: a composer that let
 * somebody pick a fifth would fail them at the signature, having already uploaded it.
 */
export function max_comment_attachments(): number;

/**
 * The longest body a comment may carry, in bytes. Exposed so a composer can say no before
 * somebody writes past it, rather than failing at the signature.
 */
export function max_comment_bytes(): number;

/**
 * The collection a channel's roster lives in. From Rust so the frontend reads where the
 * Curator writes.
 */
export function members_collection(): string;

/**
 * Seat a person in one of this identity's members-only channels and seal their invitation,
 * answering with the seating as JSON. `enc_key_b64` is the encryption key their directory
 * publishes. A person already in is answered with the seating they have.
 */
export function members_invite(app_key_hex: string, channel_key: Uint8Array, did: string, enc_key_b64: string, now_iso: string): Promise<string>;

/**
 * Take a person out of one of this identity's members-only channels, answering with how
 * many of their seatings were standing.
 */
export function members_remove(channel_id: string, did: string, now_iso: string): Promise<number>;

/**
 * The collection this identity's memberships live in.
 */
export function membership_collection(): string;

/**
 * Block `did` as of `at`, with `undo_json` (a `pin_curator::moderation::Undo`) recording
 * what the block took away. Answers whether anything was written: a block already standing
 * keeps the moment and the record it was made with.
 */
export function moderation_block(did: string, at: string, undo_json: string): Promise<boolean>;

/**
 * The collections the moderation lists live in, as a JSON array.
 */
export function moderation_collections(): string;

/**
 * Everything this identity has muted and blocked, as JSON (`Moderation`).
 */
export function moderation_read(): Promise<string>;

/**
 * Put `id` on the moderation list named `list` (`block`, `mute-person`, `mute-channel`)
 * or take it off, as of `at`. Answers whether anything was written.
 */
export function moderation_set(list: string, id: string, on: boolean, at: string): Promise<boolean>;

/**
 * Open (create) the in-memory doc engine, with the namespace + author derived from
 * the Sia AppKey. Returns the namespace id. A second call rebuilds from scratch.
 *
 * Refuses to bind until `configure_relays` has run. An endpoint built on a compiled-in
 * default would reach the network and work, against relays nobody picked, which is the
 * failure that takes longest to notice.
 */
export function open(app_key_hex: string): Promise<string>;

/**
 * Author side: open (or reopen) the write replica of a channel's doc from its
 * 32-byte namespace seed. Returns the namespace id. Idempotent — opening the same
 * channel twice reuses the replica rather than rebuilding it.
 *
 * The seed is derived by the app (from the AppKey + channelID) and handed in as
 * hex, rather than derived here from an `info` in `pin-derive`: since one
 * implementation computes it for both engines, there are no two copies to drift.
 */
export function open_channel_doc(ns_seed_hex: string): Promise<string>;

/**
 * Where this identity's own person-follow tally lives in its main doc. From Rust because
 * the engagement loop writes it and a profile page reads it.
 */
export function person_tally_collection(): string;

/**
 * The one record in `person_tally_collection`.
 */
export function person_tally_rkey(): string;

/**
 * The collection holding what this identity keeps — one record per pin.
 */
export function pinned_collection(): string;

/**
 * The rkey for one pin, from the logical item it keeps. The Curator's repack reads
 * these to learn what's in this identity's scope, so the spelling is shared.
 */
export function pinned_rkey(channel_id: string, published_at: string): string;

/**
 * Split a value into indexed TXT records under a prefix.
 */
export function pkarr_chunk_txt(prefix: string, value: string): string;

/**
 * The z-base32 public key for a 32-byte seed — the key a resolver looks up.
 */
export function pkarr_public_key(seed: Uint8Array): string;

/**
 * Publish TXT records signed by the key derived from `seed`, replacing whatever that
 * key previously pointed at. Takes seconds (DHT store latency); call in the background.
 */
export function pkarr_publish(seed: Uint8Array, records_json: string): Promise<void>;

/**
 * Rejoin a value split under a prefix. Records arrive in any order and with
 * fully-qualified names (`_c0.<pubkey>`), which is how a resolve returns them. Anything
 * not matching the prefix is ignored, so an empty string means "nothing published here".
 */
export function pkarr_rejoin_txt(records_json: string, prefix: string): string;

/**
 * Resolve a `did:dht:<key>` (or bare key) to its current TXT records, as JSON. An
 * empty array means nothing is published or resolvable — an ordinary outcome, not an
 * error.
 */
export function pkarr_resolve(key: string): Promise<string>;

/**
 * The rkey for one channel's publish state — the spelling the keep-alive loop looks
 * under, so the frontend has to write it the same way.
 */
export function published_channel_rkey(channel_id: string): string;

/**
 * The collection holding publish state.
 */
export function published_collection(): string;

/**
 * The rkey for the settings snapshot's publish state. Same contract as above: the
 * frontend writes it when it snapshots, the keep-alive loop reads it to know which
 * pointer to republish.
 */
export function published_settings_rkey(): string;

/**
 * Write a record into a channel doc (author side only — a read replica rejects it
 * with "Attempted to insert to read only replica").
 */
export function put_channel_record(ns_id: string, collection: string, rkey: string, value: Uint8Array): Promise<void>;

/**
 * Write a record. `value` is opaque bytes (the app's encrypted blob).
 */
export function put_record(collection: string, rkey: string, value: Uint8Array): Promise<void>;

/**
 * The channels this identity reads: its watches, plus each followed person's profile feed.
 *
 * The real function the pull loop and the channel-doc sync run, so the feed cannot come to
 * disagree with what the Curator keeps cached. `settings_json` is the frontend's settings
 * shape; `held_json` is `{did: DirectoryRecord}` for the followed people a record is held
 * for, and anyone missing from it comes back in `unsettled`.
 */
export function reading_channels(settings_json: string, held_json: string): string;

/**
 * The collection naming identities a screen reached for and could not answer from what
 * is held.
 */
export function request_collection(): string;

/**
 * The settings pad size, exposed so the app has one definition of it rather than a
 * copy that could drift out of step with what the padding actually does.
 */
export function settings_pad_size(): number;

/**
 * The TXT prefix the settings locator's pointer is chunked under. Read from here
 * rather than spelled again in TypeScript, because the frontend publishes this record
 * and the Curator republishes it — and a mismatch writes the pointer somewhere no
 * reader looks, which recovery cannot tell apart from having no settings at all.
 */
export function settings_pointer_prefix(): string;

/**
 * Produce a shareable DocTicket for this identity's doc (write capability + this
 * node's relay address). A peer imports it to sync. Lets a second browser tab act
 * as a sync counterpart during dev.
 */
export function share(): Promise<string>;

/**
 * Author side: mint a READ-mode ticket for a channel doc — the capability a
 * subscriber imports. Read-mode, so holding it can never write to the doc.
 * Call this while online; the ticket freezes the addresses known at this moment.
 */
export function share_channel_doc(ns_id: string): Promise<string>;

export function sia_account_snapshot(): Promise<string>;

export function sia_app_key_hex(): Promise<string | undefined>;

/**
 * Restore a session from a stored AppKey. `false` means the indexer does not
 * recognise it — approval revoked, or never registered — which sends the user back
 * to the welcome screen rather than being an error worth reporting.
 */
export function sia_connect(app_key_hex: string, indexer_url: string): Promise<boolean>;

export function sia_delete_object(id: string): Promise<void>;

export function sia_download_item(url: string): Promise<Uint8Array>;

/**
 * One object's bytes by id, for an object this identity holds — the read that needs no
 * published pointer. Errors rather than answering when it cannot be fetched.
 */
export function sia_download_object_by_id(id: string): Promise<Uint8Array>;

export function sia_generate_recovery_phrase(): string;

/**
 * One object's slabs by id, as JSON. `None` when it is not in scope — a normal
 * answer (repack asks about references that may already be gone), not an error.
 */
export function sia_get_object_slabs(id: string): Promise<string | undefined>;

export function sia_is_connected(): Promise<boolean>;

export function sia_list_pinned_objects(): Promise<string>;

export function sia_pin_from_share_url(url: string): Promise<string>;

export function sia_prune_slabs(): Promise<void>;

/**
 * The public key for an AppKey, as `ed25519:<hex>`.
 *
 * Pure, so the client can capture it at construction — the accessor that reads it
 * is synchronous, and the value is stamped into every published channel manifest.
 */
export function sia_public_key(app_key_hex: string): string;

/**
 * Finish registration with the recovery phrase; returns the AppKey hex to persist.
 */
export function sia_register(mnemonic: string): Promise<string>;

/**
 * Begin a connection and return the URL the user approves at.
 */
export function sia_request_connection(indexer_url: string): Promise<string>;

export function sia_resolve_object_id(url: string): Promise<string>;

export function sia_upload_item(bytes: Uint8Array, on_shard?: Function | null): Promise<string>;

/**
 * Bin-pack several objects into shared slabs, preserving input order.
 *
 * Takes a JS array of `Uint8Array` rather than a framed blob: framing exists on the
 * desktop only because a raw IPC body is a single blob, which is not a constraint
 * here.
 */
export function sia_upload_items_packed(items: Array<any>, on_shard?: Function | null): Promise<string>;

/**
 * `Ok` for a well-formed phrase; the error carries why, for inline validation.
 */
export function sia_validate_recovery_phrase(phrase: string): void;

/**
 * Block until the user approves at the indexer.
 *
 * One long call that polls internally until approval or expiry, rather than
 * something to re-drive from a timer. Safe to invoke twice (React strict mode mounts
 * effects twice); the second call sees an already-approved request and returns.
 */
export function sia_wait_for_approval(): Promise<void>;

/**
 * Sign one comment, returning the record as the exact JSON to store, and its own id.
 *
 * Both, because the caller needs the id to address what it just signed and deriving it a
 * second time on the far side would be a second implementation of the record's identity.
 *
 * `reference_did_dht` chooses the visibility tier exactly as it does for a gesture: the
 * author's did:dht makes the record navigable and is correct only for a public subject,
 * and passing nothing publishes the subject hash alone.
 *
 * The body is inside the signature, so the words are attributable to the key that signed
 * them however they travel and whoever publishes them. A body over the limit is refused
 * here rather than later: the host would refuse it on arrival, so signing one is work
 * nobody can use.
 *
 * `carried_json` is the files this comment brings, already uploaded — a JSON array of
 * `{url, mimeType, filename?, byteSize, contentHash}`. As JSON because this boundary takes
 * primitives, and parsed HERE rather than assembled here so the shape is the record's own
 * and one side cannot drift from the other. The bytes are uploaded before this is called,
 * which is the ordering every create in this codebase takes: a record never names bytes
 * that failed to land.
 *
 * Not to be confused with `attachment`, which is a hash naming one file OF THE POST being
 * commented on, and decides which subject this comment is about.
 */
export function sign_comment(app_key_hex: string, channel_id: string, published_at: string, version: string, reference_did_dht: string | null | undefined, attachment: string | null | undefined, body: string, carried_json: string | null | undefined, facets_json: string | null | undefined, post_author_did: string | null | undefined, now: string): string;

/**
 * Sign one endorsement of a COMMENT.
 *
 * No reference, at any visibility tier. A `SubjectRef` describes a post — an author, a
 * channel and a timestamp a reader can navigate to — and a comment's subject is derived
 * from neither of those, so coordinates here would not reproduce it and the self-check
 * would reject them. A comment's engagement is a countable token and nothing more.
 */
export function sign_comment_endorsement(app_key_hex: string, kind: string, actor: string, created_at: string, version: string, now: string): string;

/**
 * Sign one endorsement, returning the record as the exact JSON to store.
 *
 * Serialized here rather than returned as an object to stringify on the far side, so
 * the bytes that land in the doc are the ones Rust produced and the fold reads them
 * back with the same serde definition. Nothing in the path re-encodes.
 *
 * `attachment` endorses one FILE of the post rather than the post, named by its content
 * hash. It goes into the reference too when there is one, so the self-check reproduces
 * the right subject — a record whose attachment field was dropped would otherwise read as
 * an endorsement of the whole post.
 *
 * `reference_did_dht` is what chooses the visibility tier. Passing the channel author's
 * did:dht makes the record navigable and is correct ONLY for a public subject; passing
 * nothing publishes the subject hash alone, which is the answer for an unlisted or
 * private one — where a reference would give away the channel, and that it exists.
 *
 * `now` comes from the caller: `SystemTime::now()` panics on wasm32, and this is the
 * same reason the manifest transforms take their timestamp as an argument.
 */
export function sign_endorsement(app_key_hex: string, kind: string, channel_id: string, published_at: string, version: string, reference_did_dht: string | null | undefined, attachment: string | null | undefined, now: string): string;

/**
 * Sign one REPLY: a comment whose subject is another comment.
 *
 * The same record as any other comment, addressed at a different kind of subject — which is
 * the whole of what makes threading work here, and why it needs no new field. `subject`
 * names anything, a held comment is already registered as a subject by its host, so a reply
 * is folded and counted against its parent exactly as a comment is against a post.
 *
 * `version` is the PARENT's signature, which is what a comment has instead of a content
 * hash: it moves when the words do and is stable otherwise.
 *
 * No reference, at any visibility tier, for the reason `sign_comment_endorsement` gives: a
 * `SubjectRef` describes a post, and a comment's subject is derived from neither an author
 * nor a channel, so coordinates here would not reproduce it and the self-check would reject
 * them.
 */
export function sign_reply(app_key_hex: string, parent_actor: string, parent_created_at: string, version: string, body: string, carried_json: string | null | undefined, facets_json: string | null | undefined, post_author_did: string | null | undefined, post_channel_id: string, post_published_at: string, now: string): string;

export function start(): void;

/**
 * Start the channel-doc serve loop in this tab.
 *
 * Serves each owned channel as a live replica and keeps a read ticket published, so a
 * subscriber is pushed new posts rather than polling for them. It copies the sealed
 * manifest out of the main doc verbatim, so it needs no Sia session and never sees a
 * channel's content.
 */
export function start_channel_doc_loop(app_key_hex: string, cadence_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the channel live-sync loop in this tab.
 *
 * Imports each subscribed channel's doc from its author and writes what arrives into
 * `sub/<channelID>` — the same record the polling rung writes, so whatever renders is
 * already watching it.
 */
export function start_channel_sync_loop(app_key_hex: string, cadence_secs: number, retry_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the delivery loop in this tab — knock this identity's endorsements through to
 * the people they are about.
 *
 * A tab dials exactly as well as a desktop, so this is the same loop from the same crate.
 * What differs is only how long it stays open to keep making the attempt — and an
 * endorsement it doesn't get to is one the next instance picks up, since the mark that
 * says what has been delivered lives in the doc they share.
 */
export function start_deliver_loop(app_key_hex: string, cadence_secs: number, retry_secs: number, settle_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the discovery loop in this tab — go and read some of the identities this one
 * knows about and has never looked at.
 *
 * A tab resolves and downloads exactly as well as a desktop, so this is the same loop
 * from the same crate. What differs is only how long it stays open to keep going: a tab
 * that reads eight identities and closes has genuinely widened the circle, because what
 * it recorded is in the doc every instance of this identity syncs.
 */
export function start_discover_loop(app_key_hex: string, cadence_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the engagement loop in this tab — read what the graph endorsed, hold what
 * verifies, publish a tally per subject.
 *
 * The same loop a desktop runs, from the same crate. A tab reaches the network exactly as
 * well while it is open, so there is nothing about crawling that differs by device; what
 * differs is only how long it stays open to keep doing it.
 */
export function start_engagement_loop(app_key_hex: string, cadence_secs: number, crawl_every: number, on_pass: Function): Promise<void>;

/**
 * Start the identity-publishing loop in this tab — one packet under the did:dht key
 * carrying the directory pointer, the doc namespace, and every live endpoint.
 *
 * A tab publishes the same record a desktop does, from the same crate, because both
 * assemble it from the doc rather than from what they happen to know locally. That's
 * what stopped them overwriting each other.
 */
export function start_identity_loop(app_key_hex: string, namespace_id: string, cadence_secs: number, retry_secs: number, settle_secs: number, on_pass: Function): Promise<void>;

/**
 * Start this instance's registration loop in this tab.
 *
 * A tab is a real endpoint of this identity — it can be synced with and dialed over
 * its relay — so it belongs in the published set while it's open. It registers as NOT
 * durable, which is the honest difference: a desktop stays up, a tab doesn't, and a
 * peer choosing among endpoints should know which is which.
 */
export function start_instance_loop(cadence_secs: number, retry_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the Curator's locator keep-alive loop in this tab.
 *
 * The same loop the desktop runs, and it matters here for the same reason: an owned
 * channel whose locator ages off the DHT stops resolving for its subscribers, and a
 * tab is a full instance of the Curator rather than a lesser one. Uptime is what
 * differs — a tab republishes while it's open, a desktop while it's on.
 *
 * Needs no Sia session: republishing re-signs a pointer that already names its object.
 */
export function start_keep_alive_loop(app_key_hex: string, cadence_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the Curator's subscription pull loop in this tab.
 *
 * The same loop the desktop Curator runs, from the same crate — a tab is a shorter-
 * lived instance of the Curator, not a lesser one. What differs is uptime: this stops
 * when the tab closes, and a desktop's doesn't.
 *
 * Reports each pass to `on_pass` as a JSON `PullOutcome` (or an error string), which
 * is diagnostics only — the loop's actual output is the records it writes, and those
 * announce themselves on the change feed.
 *
 * Spawned locally rather than by the shared crate, because which executor a task
 * belongs on is a per-target question: here there is only one.
 */
export function start_pull_loop(app_key_hex: string, cadence_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the instance rendezvous loop in this tab — advertise where this tab can be
 * reached, and sync with the identity's other instances.
 *
 * A tab is a full peer here, not a client: it publishes its own ticket and can be
 * synced FROM as well as syncing TO. It advertises as not-durable, which is the honest
 * difference — a peer choosing among endpoints should know which one will still be
 * there in an hour.
 */
export function start_rendezvous_loop(app_key_hex: string, cadence_secs: number, retry_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the repack loop in this tab.
 *
 * The same loop the desktop Curator runs — scheduling isn't a capability boundary, so
 * a tab that's open tidies its own storage rather than waiting for a machine that
 * might not exist. It needs a connected Sia session, since every leg of a pass is a
 * Sia call.
 *
 * `now_secs` and `now_iso` come from the caller: wasm has no system clock, and the
 * loop is the wrong place to learn about one.
 */
export function start_repack_loop(app_key_hex: string, cadence_secs: number, on_pass: Function): Promise<void>;

/**
 * Start the doc-to-Sia snapshot loop in this tab.
 *
 * The identity's durability floor: whatever is in the doc, mirrored to Sia and named
 * by a published locator. One writer, reading the doc — it replaces a snapshot that
 * two React effects each took on their own debounce, racing on one pointer.
 */
export function start_snapshot_loop(app_key_hex: string, cadence_secs: number, settle_secs: number, on_pass: Function): Promise<void>;

/**
 * Join the peer(s) in `ticket` and live-sync this identity's doc with them.
 * `on_event` is invoked with a short label string per `LiveEvent` (insert-local /
 * insert-remote / sync-finished / neighbor-up|down) so the UI can show the loop is
 * alive. Subscribes BEFORE starting sync (mirroring iroh-docs' import_and_subscribe)
 * so no events are missed; the event pump runs on the local executor for the life
 * of the engine.
 *
 * NOTE (2026-07-25): the peer coordinates MUST include an address — the ticket
 * carries node id + relay URL + direct addrs. Dialing by a bare node id (letting
 * iroh discovery resolve it) does NOT work in the relay-only wasm/browser build
 * (no DNS resolver in the sandbox), so a rendezvous must publish the ticket/addr,
 * not just the id.
 */
export function start_sync(ticket: string, on_event: Function): Promise<void>;

/**
 * This instance's iroh network status, classified EXACTLY as the native Curator
 * does (see src-tauri/src/curator.rs) so the Curate page can render one interface
 * over both — a browser tab is a full peer, not a lesser tier, and its status
 * should read the same way.
 *
 * The honest browser differences show up as values, not missing fields:
 * `directAddrs` is normally empty because a tab has no listening socket, so every
 * path runs through a relay. `online` (a relay is connected) is therefore what
 * makes this tab dialable — by a peer that already holds its ADDRESS, since
 * discovery-by-bare-id doesn't resolve in wasm (see the note on `start_sync`).
 * `rpcServing` / `heyQueued` are real here too: the Router accepts the same
 * pin-keeper/0 ALPN the native Curator does.
 */
export function status(): any;

/**
 * Report every change to this instance's own doc, as `(collection, rkey, kind)`.
 *
 * This is the repo's CHANGE FEED — the "state out" half of repo-as-only-contract.
 * The frontend never has to ask whether a record moved: whatever wrote it (a peer's
 * device syncing in, or this instance's own Curator work) announces it, and one
 * listener routes by collection to decide what to re-read. It replaces per-feature
 * polling, which is what the app did before: each consumer that cared about a
 * background write ran its own timer, and every new Curator job would have added
 * another.
 *
 * Faithful, not filtered — the engine reports what happened and the frontend decides
 * what it means:
 *   - Record events (`insert-local` / `insert-remote`) carry `collection` + `rkey`,
 *     split by `pin_derive::parse_record_key` so both engines decompose keys the
 *     same way.
 *   - Stream-level events (`content-ready`, `sync-finished`, neighbor up/down) aren't
 *     about one record and carry EMPTY strings for both. `content-ready` in
 *     particular still matters: iroh-blobs content LAGS the entry, so a reader that
 *     acted only on `insert-remote` can find the value not yet readable. An empty
 *     collection means "something landed — re-check what you care about."
 *   - Local writes are reported too, so a consumer can see its own write land.
 *     Filtering them out is the caller's job (`isRemoteChange` in docs.ts).
 *
 * One pump per engine; a second call is a no-op. Only `open()` (which rebuilds the
 * engine) clears that.
 */
export function subscribe_doc_changes(on_change: Function): Promise<void>;

/**
 * The collection where counts are cached for reading.
 */
export function tally_collection(): string;

/**
 * Where one subject's count is cached. From Rust because the Curator's loops write
 * these records and the frontend reads them: an address spelled twice would have one
 * side writing where the other never looks, silently.
 */
export function tally_rkey(channel_id: string, subject: string): string;

/**
 * The collection where a subject's conversation is cached for reading.
 */
export function thread_collection(): string;

/**
 * Where one subject's conversation is cached. From Rust for the reason `tally_rkey` is:
 * the Curator's loops write these records and the frontend reads them, and an address
 * spelled twice would have one side writing where the other never looks.
 */
export function thread_rkey(channel_id: string, subject: string): string;

/**
 * Withdraw a gesture, and ask delivery and the directory to run now.
 */
export function withdraw_gesture(app_key_hex: string, kind: string, item_json: string): Promise<void>;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly access_approve: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly access_deny: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly access_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => any;
    readonly activity_collections: () => [number, number];
    readonly activity_mark_shown: (a: number, b: number) => any;
    readonly activity_page: (a: number, b: number, c: number, d: number) => any;
    readonly ask_delivery_and_directory: () => [number, number];
    readonly channel_audit_followers: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_check_followers: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly channel_doc_namespaces: () => [number, number, number];
    readonly channel_fetch_conversations: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_fetch_follower_count: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_fetch_tallies: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_id: (a: number, b: number) => [number, number, number, number];
    readonly channel_open: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly channel_open_blob: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_open_follower_count: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly channel_open_profile: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly channel_publish: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_republish_pointer: (a: number, b: number, c: number, d: number) => any;
    readonly channel_resolve: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_resolve_conversations_url: (a: number, b: number) => any;
    readonly channel_resolve_profile: (a: number, b: number, c: number, d: number) => any;
    readonly channel_resolve_tallies_url: (a: number, b: number) => any;
    readonly channel_seal: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly channel_seal_tallies: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly comment_collection: () => [number, number];
    readonly comment_files_collection: () => [number, number];
    readonly comment_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly comment_seal_collection: () => [number, number];
    readonly comment_subject: (a: number, b: number, c: number, d: number) => [number, number];
    readonly configure_relays: (a: number, b: number, c: number, d: number) => [number, number];
    readonly content_hash: (a: number, b: number) => [number, number];
    readonly content_key_collection: () => [number, number];
    readonly decrypt_for_channel: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly decrypt_settings: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly delete_channel_record: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly delete_record: (a: number, b: number, c: number, d: number) => any;
    readonly derive_channel_doc_seed: (a: number, b: number, c: number, d: number) => [number, number];
    readonly derive_channel_doc_ticket_seed: (a: number, b: number) => [number, number];
    readonly derive_channel_locator_seed: (a: number, b: number) => [number, number];
    readonly derive_did_dht_seed: (a: number, b: number) => [number, number];
    readonly derive_pinned_key: (a: number, b: number) => [number, number];
    readonly derive_published_key: (a: number, b: number) => [number, number];
    readonly derive_rendezvous_instance_seed: (a: number, b: number, c: number, d: number) => [number, number];
    readonly derive_rendezvous_seed: (a: number, b: number) => [number, number];
    readonly derive_settings_key: (a: number, b: number) => [number, number];
    readonly derive_settings_locator_seed: (a: number, b: number) => [number, number];
    readonly derive_snapshot_key: (a: number, b: number) => [number, number];
    readonly directory_collection: () => [number, number];
    readonly discovery_budget: () => number;
    readonly discovery_frontier: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly discovery_full_cap: () => number;
    readonly discovery_refresh_share: () => number;
    readonly encrypt_for_channel: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly encrypt_settings: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly endorse_collection: () => [number, number];
    readonly endorse_comment_rkey: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly endorse_gesture: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => any;
    readonly endorse_rkey: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number];
    readonly endorsement_verify: (a: number, b: number) => [number, number];
    readonly engagement_subject: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly fold_channel_follows: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly follow_rkey: (a: number, b: number) => [number, number];
    readonly gesture_record: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number) => [number, number, number, number];
    readonly gesture_rkey: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly get_channel_record: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly get_record: (a: number, b: number, c: number, d: number) => any;
    readonly import_channel_doc: (a: number, b: number, c: any) => any;
    readonly is_snapshot_tag: (a: number, b: number) => number;
    readonly join_decision_collection: () => [number, number];
    readonly join_denied_collection: () => [number, number];
    readonly join_inbox_collection: () => [number, number];
    readonly join_request_collection: () => [number, number];
    readonly list_all: () => any;
    readonly list_records: (a: number, b: number) => any;
    readonly manifest_add_repost: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly manifest_append_item: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly manifest_build_item: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly manifest_create_channel: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly manifest_delete_item: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly manifest_edit_channel: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly manifest_edit_item: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => [number, number, number, number];
    readonly manifest_enumerate_retract: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly manifest_remove_attachment: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => [number, number, number, number];
    readonly manifest_remove_repost: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly max_comment_attachments: () => number;
    readonly max_comment_bytes: () => number;
    readonly members_collection: () => [number, number];
    readonly members_invite: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => any;
    readonly members_remove: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly membership_collection: () => [number, number];
    readonly moderation_block: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly moderation_collections: () => [number, number];
    readonly moderation_read: () => any;
    readonly moderation_set: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => any;
    readonly open: (a: number, b: number) => any;
    readonly open_channel_doc: (a: number, b: number) => any;
    readonly person_tally_collection: () => [number, number];
    readonly person_tally_rkey: () => [number, number];
    readonly pinned_collection: () => [number, number];
    readonly pinned_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly pkarr_chunk_txt: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly pkarr_public_key: (a: number, b: number) => [number, number, number, number];
    readonly pkarr_publish: (a: number, b: number, c: number, d: number) => any;
    readonly pkarr_rejoin_txt: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly pkarr_resolve: (a: number, b: number) => any;
    readonly published_channel_rkey: (a: number, b: number) => [number, number];
    readonly published_collection: () => [number, number];
    readonly published_settings_rkey: () => [number, number];
    readonly put_channel_record: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly put_record: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly reading_channels: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly request_collection: () => [number, number];
    readonly settings_pad_size: () => number;
    readonly settings_pointer_prefix: () => [number, number];
    readonly share: () => any;
    readonly share_channel_doc: (a: number, b: number) => any;
    readonly sia_account_snapshot: () => any;
    readonly sia_app_key_hex: () => any;
    readonly sia_connect: (a: number, b: number, c: number, d: number) => any;
    readonly sia_delete_object: (a: number, b: number) => any;
    readonly sia_download_item: (a: number, b: number) => any;
    readonly sia_download_object_by_id: (a: number, b: number) => any;
    readonly sia_generate_recovery_phrase: () => [number, number];
    readonly sia_get_object_slabs: (a: number, b: number) => any;
    readonly sia_is_connected: () => any;
    readonly sia_list_pinned_objects: () => any;
    readonly sia_pin_from_share_url: (a: number, b: number) => any;
    readonly sia_prune_slabs: () => any;
    readonly sia_public_key: (a: number, b: number) => [number, number, number, number];
    readonly sia_register: (a: number, b: number) => any;
    readonly sia_request_connection: (a: number, b: number) => any;
    readonly sia_resolve_object_id: (a: number, b: number) => any;
    readonly sia_upload_item: (a: number, b: number, c: number) => any;
    readonly sia_upload_items_packed: (a: any, b: number) => any;
    readonly sia_validate_recovery_phrase: (a: number, b: number) => [number, number];
    readonly sia_wait_for_approval: () => any;
    readonly sign_comment: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number, q: number, r: number, s: number, t: number, u: number, v: number) => [number, number, number, number];
    readonly sign_comment_endorsement: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number) => [number, number, number, number];
    readonly sign_endorsement: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number) => [number, number, number, number];
    readonly sign_reply: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number, q: number, r: number, s: number, t: number, u: number, v: number) => [number, number, number, number];
    readonly start_channel_doc_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_channel_sync_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_deliver_loop: (a: number, b: number, c: number, d: number, e: number, f: any) => any;
    readonly start_discover_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_engagement_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_identity_loop: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: any) => any;
    readonly start_instance_loop: (a: number, b: number, c: any) => any;
    readonly start_keep_alive_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_pull_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_rendezvous_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_repack_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_snapshot_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_sync: (a: number, b: number, c: any) => any;
    readonly status: () => [number, number, number];
    readonly subscribe_doc_changes: (a: any) => any;
    readonly tally_collection: () => [number, number];
    readonly tally_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly thread_collection: () => [number, number];
    readonly thread_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly withdraw_gesture: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly start: () => void;
    readonly __wbg_intounderlyingsource_free: (a: number, b: number) => void;
    readonly intounderlyingsource_cancel: (a: number) => void;
    readonly intounderlyingsource_pull: (a: number, b: any) => any;
    readonly __wbg_intounderlyingbytesource_free: (a: number, b: number) => void;
    readonly __wbg_intounderlyingsink_free: (a: number, b: number) => void;
    readonly intounderlyingbytesource_autoAllocateChunkSize: (a: number) => number;
    readonly intounderlyingbytesource_cancel: (a: number) => void;
    readonly intounderlyingbytesource_pull: (a: number, b: any) => any;
    readonly intounderlyingbytesource_start: (a: number, b: any) => void;
    readonly intounderlyingbytesource_type: (a: number) => number;
    readonly intounderlyingsink_abort: (a: number, b: any) => any;
    readonly intounderlyingsink_close: (a: number) => any;
    readonly intounderlyingsink_write: (a: number, b: any) => any;
    readonly ring_core_0_17_14__bn_mul_mont: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__5: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__6: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_c48f343628821388___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_c48f343628821388___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_de45a7a84d3dc97e___features__gen_CloseEvent__CloseEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_de45a7a84d3dc97e___features__gen_MessageEvent__MessageEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true_: (a: number, b: number) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__1_: (a: number, b: number) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__2_: (a: number, b: number) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__3_: (a: number, b: number) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__4_: (a: number, b: number) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_destroy_closure: (a: number, b: number) => void;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
