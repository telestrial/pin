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
 * Give up on an upload: what it made is deleted, now or when it lands.
 */
export function abandon_upload(upload_id: string): Promise<void>;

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
 * A command planned over records handed in — `pin_curator::api::plan_over`, for the
 * integration tier's map, which has no doc. `entries_json` is `[{collection, rkey, value}]`;
 * `device` and `staged` are what its stand-in staging store holds, `pending_json` the
 * pending record a cancel names, and `uploaded_json` its finished uploads as
 * `{uploadID: [attachment]}`.
 */
export function api_plan_over(app_key_hex: string, request: string, entries_json: string, restored: boolean, device: string | null | undefined, staged: string[], pending_json: string | null | undefined, uploaded_json: string | null | undefined, now: string): string;

/**
 * A read answered over records handed in — `pin_curator::api::read_over`.
 */
export function api_read_over(app_key_hex: string, request: string, entries_json: string, restored: boolean): string;

/**
 * Ask the deliver, identity and engagement loops to run now — after an own act's record was
 * deleted some way other than through its command, as the web's withdrawal ledger retries
 * one.
 */
export function ask_after_own_act(): void;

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
 * Commit an owned channel's manifest through the Curator: seal it as its author, upload
 * it, point the locator at it, record the publish state and the blob, reclaim the
 * generation two back, and ask delivery. Returns `Published` as JSON.
 */
export function channel_commit(app_key_hex: string, channel_key: Uint8Array, manifest_json: string): Promise<string>;

/**
 * What a deleted channel's manifest locator names, for the int tier's fake locator.
 */
export function channel_deleted_pointer(): string;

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
 * Point a deleted channel's manifest locator at `pin_channel::DELETED_POINTER`, keeping the
 * marker for this identity's instances to answer with (`pin_curator::mark_own_deleted`).
 */
export function channel_mark_deleted(channel_key: Uint8Array): Promise<void>;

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
 * `"deleted"`, `"gone"` or `undefined`, for a channel read's error message — see
 * `pin_channel::read_error_kind`.
 */
export function channel_read_error_kind(message: string): string | undefined;

/**
 * The messages a channel read fails with when the channel is deleted and when its object
 * is not held, for the int tier's fake locator to fail the same way.
 */
export function channel_read_errors(): string[];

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
 * Where a channel's conversations are (`pin_curator::locate_conversations`), as JSON
 * `{"url":…,"held":…}`, or `undefined` when nothing is published and nothing is held.
 */
export function channel_resolve_conversations_url(channel_key: Uint8Array, author: string, app_key_hex?: string | null): Promise<string | undefined>;

/**
 * What a channel's page shows to somebody holding only K: its profile JSON, or `undefined`
 * when nothing is published or the channel shows no page to non-members.
 */
export function channel_resolve_profile(channel_key: Uint8Array, author: string): Promise<string | undefined>;

/**
 * Where a channel's tallies are (`pin_curator::locate_tallies`), as JSON `{"url":…,
 * "held":…}`, or `undefined` when nothing is published and nothing is held.
 */
export function channel_resolve_tallies_url(channel_key: Uint8Array, author: string, app_key_hex?: string | null): Promise<string | undefined>;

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
 * The sighting a channel visit leaves over the one held, as JSON, or `undefined` when it
 * would say nothing new. `manifest_json` when the visit read the channel, with
 * `conversations_json` when its conversations read too, each with the URL it was read from,
 * and `tallies_url` when its counts read; `profile_json` when only its profile could be;
 * `fresh` when the pointer named what was read now. For the integration tier's fake visit,
 * which does the reading and leaves the rule to Rust.
 */
export function channel_sighting_after(held_json: string | null | undefined, channel_key: Uint8Array, author: string, own_did: string, manifest_json: string | null | undefined, manifest_url: string | null | undefined, conversations_json: string | null | undefined, conversations_url: string | null | undefined, tallies_url: string | null | undefined, profile_json: string | null | undefined, now_iso: string, fresh: boolean): string | undefined;

/**
 * What a channel visit read that opened nothing comes to (`pin_curator::sightings::visit_miss`),
 * as JSON `{"gone": why | null, "sighting": … | null}`: why it is gone, if it is, as
 * `pin_curator::gone::Why` serializes, and the sighting it leaves over `held_json` when that
 * moved. `pointer` is `deleted`, `current`, `absent` or `unknown`; `directory` is `lists`,
 * `omits` or `notRead`. For the integration tier's fake visit, which does the reading and
 * leaves the rule to Rust.
 */
export function channel_visit_miss(held_json: string | null | undefined, pointer: string, directory: string, object_missing: boolean, now_iso: string): string;

/**
 * The collection holding the comments this identity has written.
 */
export function comment_collection(): string;

/**
 * Write a comment the frontend drafted — its marks and its record — and ask delivery and
 * the directory to run now. Answers its id.
 */
export function comment_command(app_key_hex: string, draft_json: string, now: string): Promise<string>;

/**
 * The collection naming the Sia objects a comment's files were uploaded as.
 *
 * Written here, swept by the Curator: the composer is where the bytes go up and so is the
 * only place that learns the object ids, and reclaiming them is credential-bound work that
 * belongs with the rest of the Curator's housekeeping.
 */
export function comment_files_collection(): string;

/**
 * What writing a comment writes, in order, and its id, as JSON —
 * `{commentID, writes: [{collection, rkey, value}]}` with each value the exact text to
 * store. The command's own plan apart from any doc, for the integration tier's map.
 */
export function comment_plan(app_key_hex: string, draft_json: string, now: string): string;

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
 * What taking a comment back deletes, in order, as JSON `[{collection, rkey}]`.
 */
export function comment_withdrawal_plan(item_json: string, comment_id: string): string;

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
 * Run a command from the Curator's API (`pin_curator::api`). The answer is the API's JSON,
 * errors included; this rejects only when there is no engine to ask.
 */
export function curator_call(request: string): Promise<string>;

/**
 * Answer a read from the Curator's API.
 */
export function curator_read(request: string): Promise<string>;

/**
 * The collections a read depends on, so the client can read again when one changes.
 */
export function curator_read_collections(request: string): string[];

/**
 * Open a base64 blob sealed under a channel key. The plaintext is UTF-8 (a manifest's
 * JSON), so this returns it as a string.
 */
export function decrypt_for_channel(key: Uint8Array, blob_b64: string): string;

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
 * The record a visit makes of somebody from their packet and the directory blob it names,
 * as JSON, or `undefined` when the packet names no directory. For the integration tier's
 * fake visit, which does the reading and leaves the rule to Rust.
 */
export function directory_record_from(records_json: string, blob_json: string, now_iso: string): string | undefined;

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
 * engagement crawl reads exactly that set already. `first_json` is who is read ahead of it.
 */
export function discovery_frontier(r0_json: string, held_json: string, first_json: string): string;

/**
 * Seal a UTF-8 string under a channel key, returning the base64 blob.
 */
export function encrypt_for_channel(key: Uint8Array, plaintext: string): string;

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
 * `pin_curator::ladder::decide` for the int tier's fake reads: what the pointer answered
 * (`answered` false when nobody did; `pointer_url` the URL it named, absent when none) and
 * the URL held for it, to `{"kind":"url","url","freshness"}`, `{"kind":"deleted"}`,
 * `{"kind":"absent"}` or `{"kind":"unknown"}`.
 */
export function ladder_decide(answered: boolean, pointer_url?: string | null, held?: string | null): string;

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
 * Read somebody for a screen that is not looking at them — a name, a portal, a follow
 * (`pin_curator::look_up_person`): as `visit_person`, with no sighting.
 */
export function look_up_person(app_key_hex: string, did: string): Promise<string>;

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
 * `manifest_json` as the own-manifest commit commits it: `conversations` set from whether the
 * channel's conversations have been published. The commit's own rule, for the integration
 * tier's fake.
 */
export function manifest_stamp_conversations(manifest_json: string, published: boolean): string;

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
 * Everyone the mention picker can offer, ranked with the people in `context` first — see
 * `pin_curator::people`. As JSON, a list of `MentionCandidate`.
 */
export function mention_candidates(app_key_hex: string, context: string[]): Promise<string>;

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
 * A pending record marked cancelled — what a `cancel` write does, for the integration
 * tier's map. `None` when the record does not read.
 */
export function pending_cancelled(record: string): string | undefined;

/**
 * The person sighting a profile visit leaves over the one held, as JSON, or `undefined`
 * when it would say nothing new. For the integration tier's fake visit.
 */
export function person_sighting_after(held_json: string | null | undefined, now_iso: string): string | undefined;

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
 * empty array means a relay answered that nothing is published — an ordinary outcome.
 * No relay answering rejects: that says nothing about the key.
 */
export function pkarr_resolve(key: string): Promise<string>;

/**
 * What publishing object `id` at `url` makes of the publish state `prev_json`, and the
 * generation it frees: `{"state": …, "reclaim": id | null}`. The commit's own rule apart
 * from any network, for the integration tier's fake.
 */
export function publish_state_after(prev_json: string | null | undefined, id: string, url: string): string;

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
 * The collection the pull loop keeps its per-channel marks in.
 */
export function pull_collection(): string;

/**
 * Why a channel this identity reads is gone, from its pull mark's bytes, as
 * `pin_curator::gone::Why` serializes (`deleted`, `unadvertised`, `unpublished`,
 * `objectMissing`); `undefined` when the mark carries no verdict.
 */
export function pull_mark_gone(mark: Uint8Array): string | undefined;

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

/**
 * Whether a phrase is that existing account's. Registers nothing.
 */
export function sia_matches_existing_app_key(mnemonic: string): Promise<boolean>;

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
 * Whether the Sia account just approved with already has a Pin account.
 */
export function sia_reconnecting(): Promise<boolean>;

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
 * A channel's sighting rkey, from Rust so the frontend reads where the Curator writes.
 */
export function sighting_channel_rkey(channel_id: string): string;

/**
 * The collection holding what this identity has looked at.
 */
export function sighting_collection(): string;

/**
 * A person's sighting rkey.
 */
export function sighting_person_rkey(did: string): string;

/**
 * Add the next piece of a staged file. Answers how much has been written in all.
 */
export function stage_append(staged_id: string, bytes: Uint8Array): Promise<number>;

/**
 * Start a staged file. Answers `{stagedID, durable}` as JSON.
 */
export function stage_begin(): Promise<string>;

/**
 * Let go of a staged file nothing will upload: a draft given up before its upload began.
 */
export function stage_discard(staged_id: string): Promise<void>;

/**
 * Finish a staged file. Answers its size.
 */
export function stage_end(staged_id: string): Promise<number>;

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
 * Start the pending-command loop in this tab: it finishes what a command accepted
 * (`pin_curator::pending`). The loop the desktop runs; it needs a connected Sia session,
 * since finishing is commits and deletes. Idempotent.
 */
export function start_pending_loop(app_key_hex: string): Promise<void>;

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
 * Upload staged files under the request's upload id: `{uploadID, files: [{stagedID,
 * mimeType, filename?}]}`. Calls `on_progress(sent, expected)` per shard sent; `expected`
 * is an estimate, and `sent` can pass it. Answers the attachments, in order, as JSON.
 */
export function upload_staged(request: string, on_progress: Function): Promise<string>;

/**
 * A page landing on a channel: read it now through the crawl's network, record the
 * sighting, and answer with what was found, as JSON — `{"kind":"read","manifest":…}`,
 * `membersOnly` with its profile, `notInvited`, `opening`, `absent` or `unreachable`.
 * Needs the engine, not the discovery loop.
 */
export function visit_channel(app_key_hex: string, channel_key: Uint8Array, author: string): Promise<string>;

/**
 * A page landing on somebody (`pin_curator::visit_person`): read them along the ladder,
 * record them and the sighting, and answer with what was found — `{"kind":"read","record":
 * …,"freshness":"fresh"|"held"}`, `{"kind":"absent"}` or `{"kind":"unreachable","reason":
 * …}`. Needs the engine, not the discovery loop.
 */
export function visit_person(app_key_hex: string, did: string): Promise<string>;

/**
 * Take a comment back, and ask delivery and the directory to run now.
 */
export function withdraw_comment_command(app_key_hex: string, item_json: string, comment_id: string): Promise<void>;

/**
 * Withdraw a gesture, and ask delivery and the directory to run now.
 */
export function withdraw_gesture(app_key_hex: string, kind: string, item_json: string): Promise<void>;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly abandon_upload: (a: number, b: number) => any;
    readonly access_approve: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly access_deny: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly access_request: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => any;
    readonly activity_collections: () => [number, number];
    readonly activity_mark_shown: (a: number, b: number) => any;
    readonly activity_page: (a: number, b: number, c: number, d: number) => any;
    readonly api_plan_over: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number, q: number) => [number, number, number, number];
    readonly api_read_over: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly ask_after_own_act: () => [number, number];
    readonly channel_audit_followers: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_check_followers: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly channel_commit: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_deleted_pointer: () => [number, number];
    readonly channel_doc_namespaces: () => [number, number, number];
    readonly channel_fetch_conversations: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_fetch_follower_count: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_fetch_tallies: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_id: (a: number, b: number) => [number, number, number, number];
    readonly channel_mark_deleted: (a: number, b: number) => any;
    readonly channel_open: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly channel_open_blob: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly channel_open_follower_count: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly channel_open_profile: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly channel_read_error_kind: (a: number, b: number) => [number, number];
    readonly channel_read_errors: () => [number, number];
    readonly channel_republish_pointer: (a: number, b: number, c: number, d: number) => any;
    readonly channel_resolve: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_resolve_conversations_url: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_resolve_profile: (a: number, b: number, c: number, d: number) => any;
    readonly channel_resolve_tallies_url: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly channel_seal: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number, number];
    readonly channel_seal_tallies: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly channel_sighting_after: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number, n: number, o: number, p: number, q: number, r: number, s: number, t: number, u: number, v: number, w: number) => [number, number, number, number];
    readonly channel_visit_miss: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => [number, number, number, number];
    readonly comment_collection: () => [number, number];
    readonly comment_command: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly comment_files_collection: () => [number, number];
    readonly comment_plan: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly comment_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly comment_seal_collection: () => [number, number];
    readonly comment_subject: (a: number, b: number, c: number, d: number) => [number, number];
    readonly comment_withdrawal_plan: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly configure_relays: (a: number, b: number, c: number, d: number) => [number, number];
    readonly content_hash: (a: number, b: number) => [number, number];
    readonly content_key_collection: () => [number, number];
    readonly curator_call: (a: number, b: number) => any;
    readonly curator_read: (a: number, b: number) => any;
    readonly curator_read_collections: (a: number, b: number) => [number, number, number, number];
    readonly decrypt_for_channel: (a: number, b: number, c: number, d: number) => [number, number, number, number];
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
    readonly derive_settings_locator_seed: (a: number, b: number) => [number, number];
    readonly derive_snapshot_key: (a: number, b: number) => [number, number];
    readonly directory_collection: () => [number, number];
    readonly directory_record_from: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly discovery_frontier: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly encrypt_for_channel: (a: number, b: number, c: number, d: number) => [number, number, number, number];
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
    readonly ladder_decide: (a: number, b: number, c: number, d: number, e: number) => [number, number];
    readonly list_all: () => any;
    readonly list_records: (a: number, b: number) => any;
    readonly look_up_person: (a: number, b: number, c: number, d: number) => any;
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
    readonly manifest_stamp_conversations: (a: number, b: number, c: number) => [number, number, number, number];
    readonly max_comment_attachments: () => number;
    readonly max_comment_bytes: () => number;
    readonly members_collection: () => [number, number];
    readonly members_invite: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number) => any;
    readonly members_remove: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly membership_collection: () => [number, number];
    readonly mention_candidates: (a: number, b: number, c: number, d: number) => any;
    readonly moderation_block: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly moderation_collections: () => [number, number];
    readonly moderation_read: () => any;
    readonly moderation_set: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => any;
    readonly open: (a: number, b: number) => any;
    readonly open_channel_doc: (a: number, b: number) => any;
    readonly pending_cancelled: (a: number, b: number) => [number, number];
    readonly person_sighting_after: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly person_tally_collection: () => [number, number];
    readonly person_tally_rkey: () => [number, number];
    readonly pinned_collection: () => [number, number];
    readonly pinned_rkey: (a: number, b: number, c: number, d: number) => [number, number];
    readonly pkarr_chunk_txt: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly pkarr_public_key: (a: number, b: number) => [number, number, number, number];
    readonly pkarr_publish: (a: number, b: number, c: number, d: number) => any;
    readonly pkarr_rejoin_txt: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly pkarr_resolve: (a: number, b: number) => any;
    readonly publish_state_after: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly published_channel_rkey: (a: number, b: number) => [number, number];
    readonly published_collection: () => [number, number];
    readonly published_settings_rkey: () => [number, number];
    readonly pull_collection: () => [number, number];
    readonly pull_mark_gone: (a: number, b: number) => [number, number];
    readonly put_channel_record: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => any;
    readonly put_record: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly reading_channels: (a: number, b: number, c: number, d: number) => [number, number, number, number];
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
    readonly sia_matches_existing_app_key: (a: number, b: number) => any;
    readonly sia_pin_from_share_url: (a: number, b: number) => any;
    readonly sia_prune_slabs: () => any;
    readonly sia_public_key: (a: number, b: number) => [number, number, number, number];
    readonly sia_reconnecting: () => any;
    readonly sia_register: (a: number, b: number) => any;
    readonly sia_request_connection: (a: number, b: number) => any;
    readonly sia_resolve_object_id: (a: number, b: number) => any;
    readonly sia_upload_item: (a: number, b: number, c: number) => any;
    readonly sia_upload_items_packed: (a: any, b: number) => any;
    readonly sia_validate_recovery_phrase: (a: number, b: number) => [number, number];
    readonly sia_wait_for_approval: () => any;
    readonly sighting_channel_rkey: (a: number, b: number) => [number, number];
    readonly sighting_collection: () => [number, number];
    readonly sighting_person_rkey: (a: number, b: number) => [number, number];
    readonly stage_append: (a: number, b: number, c: number, d: number) => any;
    readonly stage_begin: () => any;
    readonly stage_discard: (a: number, b: number) => any;
    readonly stage_end: (a: number, b: number) => any;
    readonly start_channel_doc_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_channel_sync_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_deliver_loop: (a: number, b: number, c: number, d: number, e: number, f: any) => any;
    readonly start_discover_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_engagement_loop: (a: number, b: number, c: number, d: number, e: any) => any;
    readonly start_identity_loop: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: any) => any;
    readonly start_instance_loop: (a: number, b: number, c: any) => any;
    readonly start_keep_alive_loop: (a: number, b: number, c: number, d: any) => any;
    readonly start_pending_loop: (a: number, b: number) => any;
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
    readonly upload_staged: (a: number, b: number, c: any) => any;
    readonly visit_channel: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
    readonly visit_person: (a: number, b: number, c: number, d: number) => any;
    readonly withdraw_comment_command: (a: number, b: number, c: number, d: number, e: number, f: number) => any;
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
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___IteratorNext__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__6: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__7: (a: number, b: number, c: any) => [number, number];
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_: (a: number, b: number, c: any, d: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_CloseEvent__CloseEvent______true_: (a: number, b: number, c: any) => void;
    readonly wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_MessageEvent__MessageEvent______true_: (a: number, b: number, c: any) => void;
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
    readonly __externref_drop_slice: (a: number, b: number) => void;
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
