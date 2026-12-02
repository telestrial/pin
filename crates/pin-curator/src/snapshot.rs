//! Mirror the whole doc to Sia, and keep the pointer to it published.
//!
//! This is the identity's durability floor. A browser's replica is in memory, so a tab
//! that closes keeps nothing; a fresh device holds nothing at all. Both get their state
//! back by downloading this snapshot and putting the records back, which makes it the
//! single artifact standing between a recovery phrase and an account.
//!
//! ONE WRITER, and that is the point of moving it here. It ran as a side effect of two
//! separate React effects — the settings mirror and the pin mirror — each on its own
//! debounce with its own in-flight flag and no knowledge of the other. A settings change
//! and a pin inside the same window therefore produced two concurrent whole-doc uploads
//! racing on one pointer, either of which could finish last and leave the published
//! locator naming the older snapshot. The same shape the identity record had before its
//! publisher was made singular.
//!
//! It reads the DOC, never a UI store — which is what makes one writer possible at all.
//! Whatever is in the doc is what gets mirrored, so who put it there stops mattering.
//!
//! FINGERPRINTED so a quiet pass is free. Uploading is a Sia object plus a DHT publish
//! plus a prune of the object it supersedes; doing that when nothing moved would make
//! every idle cadence expensive. The fingerprint travels in the publish state rather
//! than in memory, so restarting doesn't re-upload an unchanged doc — and so a second
//! device reading the synced doc knows the mirror is current without taking its own.
//!
//! And it EXCLUDES publish state from what it covers, which is the one thing to keep
//! straight here: the record carrying the fingerprint cannot be inside the fingerprint.
//! See `fingerprint_of`, which has the reasoning and the rule for where a new collection
//! belongs.

use std::sync::Arc;
use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, engine::LiveEvent, store::Query, AuthorId};
use n0_future::StreamExt as _;
use pin_derive::{RecordKey, PUBLISHED_SETTINGS_RKEY, SETTINGS_POINTER_PREFIX};

use crate::{read_record, write_published};

/// Everything a pass needs, gathered by whichever engine is running it.
pub struct SnapshotContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// A connected Sia session — the snapshot is an upload, and superseding one is a
    /// delete.
    pub sia: Arc<pin_sia::Session>,
    /// The Sia AppKey: the snapshot key, the publish-state key and the locator seed all
    /// derive from it.
    pub app_key: [u8; 32],
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SnapshotOutcome {
    /// True when the doc was unchanged since the last snapshot, so nothing was
    /// uploaded. The steady state.
    pub unchanged: bool,
    /// Records mirrored, when one was taken.
    pub records: usize,
    /// Index chunks that are objects of their own in the snapshot now current, when one
    /// was taken. Zero while the whole doc fits the first object.
    pub chunks: usize,
    /// Of those, how many this pass uploaded; the rest kept their objects.
    pub chunks_uploaded: usize,
    /// The share URL of the snapshot now current — whether this pass wrote it or a
    /// previous one did. The frontend caches this so its boot read stays a plain
    /// download.
    pub url: Option<String>,
    /// Whether the locator was republished this pass. Best-effort: a snapshot the DHT
    /// hasn't heard about is still readable on any device holding the pointer, still
    /// findable by any device that can walk this identity's scope, and republished by the
    /// keep-alive loop regardless.
    pub published: bool,
    /// Whether the superseded object was reclaimed. Best-effort for the same reason a
    /// failed prune is survivable: the new snapshot is already pointed at, so what's
    /// left behind is a reclaimable orphan rather than a broken pointer.
    pub pruned: bool,
}

/// One record in the snapshot: collection, rkey, value.
///
/// Short field names keep the JSON compact — a snapshot carries every record an
/// identity holds. The names and the base64 are a contract with `crate::restore`, the
/// only thing that opens these; a rename here doesn't error, it produces a
/// snapshot that restores nothing.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
struct SnapshotEntry {
    c: String,
    k: String,
    v: String,
}

/// Which publish-state record the snapshot's pointer lives in.
///
/// Identity-level, and therefore UNPREFIXED — there is one settings snapshot, not one
/// per anything. This wrapped the constant in `published_channel_rkey` and so wrote
/// `channel:settings`, while the keep-alive loop and the frontend's boot cache both read
/// `settings`. Neither errored: they found no record, read that as "nothing published
/// yet", and the locator a device holding only the recovery phrase follows went
/// unrepublished between snapshots.
fn settings_rkey() -> &'static str {
    PUBLISHED_SETTINGS_RKEY
}

/// Collections that are INDEX rather than core: what the crawl and the reading queue have
/// learned about other people and the channels they name. Everything else is core.
///
/// The split decides where a record sits in the mirror, never whether it is mirrored.
/// Core is this identity's own and published state, and the loops that publish current
/// state may not start until the restore has put it back, so ALL of it goes in the first
/// object. The index grows with how much of the network has been read and a re-read
/// rebuilds most of it, so it fills the rest of that object and overflows into chunks.
const INDEX_COLLECTIONS: [&str; 3] = [
    pin_derive::DIRECTORY_COLLECTION,
    pin_derive::SIGHTING_COLLECTION,
    pin_derive::HELD_PACKET_COLLECTION,
];

/// What the first object may hold once sealed: one slab at the shard counts `pin-sia`
/// uploads with (10 data shards of 4 MiB). An upload costs a whole slab however little it
/// holds, so filling the slab with index costs nothing the upload was not already paying.
const FIRST_OBJECT_BYTES: usize = 40 * 1024 * 1024;

/// What one overflow chunk may hold once sealed, before it splits in two.
///
/// PROVISIONAL (2026-10-29), one sector. Changed chunks go up together in one packed
/// upload, so this does not decide what a save costs in slabs; it decides how much a save
/// rewrites when one record in a chunk moves, and how many objects a cold restore
/// downloads. Settle it against measured saves once an index actually overflows.
const CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Room kept in the first object for each overflow chunk's share URL, which is known only
/// after the chunks have uploaded. A Sia share URL is ~250 bytes.
const URL_ALLOWANCE: usize = 512;

/// The snapshot's publish state: the fields every publish state carries, plus the chunk
/// table. The same record `read_published` reads; the keep-alive and the frontend's boot
/// cache read `url` off it and ignore the rest.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct SnapshotState {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, rename = "olderId", skip_serializing_if = "Option::is_none")]
    older_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fp: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chunks: Vec<ChunkRef>,
}

/// One chunk of the index as last published: where its key range starts, a fingerprint of
/// what it held, and — when it went out as an object of its own — which object.
///
/// Kept for EVERY chunk, inlined ones included, because the boundaries are what keep a
/// save from rewriting chunks that did not move: the next pass sorts records into the same
/// ranges, so a range nothing touched hashes the same and keeps its object.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
struct ChunkRef {
    /// The first key of the range, as `collection/rkey`. The range runs to the next
    /// chunk's `from`, and the first chunk's lower bound is open.
    from: String,
    fp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

/// The first object, as the restore reads it — a contract with `crate::restore`, the only
/// thing that opens one. Each overflow chunk is a bare `[{c,k,v}]`
/// array under the same key.
#[derive(serde::Serialize)]
struct FirstObject<'a> {
    /// Core, then the index chunks inlined to fill the slab.
    entries: Vec<&'a SnapshotEntry>,
    /// Share URLs of the chunks that went out as objects of their own, in key order.
    chunks: Vec<&'a str>,
}

/// How one pass lays the doc out.
struct Plan {
    core: Vec<SnapshotEntry>,
    /// Every index chunk in key order. The inlined ones are a prefix.
    chunks: Vec<PlannedChunk>,
}

struct PlannedChunk {
    from: String,
    entries: Vec<SnapshotEntry>,
    fp: String,
    inline: bool,
}

/// One pass: mirror the doc if it has moved since the last one.
///
/// THE LAYOUT (agreed 2026-10-29, expected to be adjusted): the first object holds all of
/// core, then index chunks in key order until one slab is full; the remaining chunks are
/// objects of their own, listed by URL inside the first object. The settings locator and
/// the snapshot tag both name the first object, so finding the snapshot is unchanged.
///
/// A save uploads the first object every time (core moved, or a chunk's URL did) and only
/// the overflow chunks whose contents moved, together in one packed upload. Deferred
/// collections bring index writes here at most every cadence, so most saves are one upload.
///
/// KNOWN LIMITATIONS, left for later:
/// - No ranking decides which index fills the first slab; it is key order. A followed
///   person's or a member's record can land in a later chunk, so a cold restore reads them
///   as not yet held until it arrives — a slower start, never wrong state. Ranking members
///   and followed people first, then attention, is the optimization if that start matters.
///   A cold start is every load of a browser tab and a fresh install of the desktop.
/// - Chunks split when they outgrow `CHUNK_BYTES` and never merge, so an index that shrinks
///   leaves small chunks behind until it grows into them again.
/// - Core is never cut to fit. A core larger than one slab makes the first object span
///   several, which costs more and stays correct.
pub async fn snapshot_once(ctx: &SnapshotContext) -> Result<SnapshotOutcome, String> {
    let entries = read_all(ctx).await?;
    let fingerprint = fingerprint_of(&entries)?;
    // What the doc holds now, by address: once a snapshot of it is durable, a deletion
    // remembered on this device and absent here cannot come back (`crate::withdrawn`).
    let ledger = crate::withdrawn::ledger(&ctx.author_id);
    let holds: std::collections::HashSet<String> = if ledger.is_some() {
        entries
            .iter()
            .map(|e| crate::withdrawn::address(&e.c, &e.k))
            .collect()
    } else {
        Default::default()
    };

    let rkey = settings_rkey();
    let published_key = pin_derive::published_key(&ctx.app_key);
    let previous: Option<SnapshotState> =
        crate::read_published_as(&ctx.doc, &ctx.blobs, ctx.author_id, &published_key, rkey).await;
    if already_mirrored(
        previous.as_ref().and_then(|p| p.fp.as_deref()),
        &fingerprint,
    ) {
        // Already mirrored as it stands, so its durable copy lacks what it lacks.
        if let Some(ledger) = &ledger {
            ledger.forget_absent(&holds).await;
        }
        let url = previous.and_then(|p| p.url);
        if let Some(url) = &url {
            crate::restore::cache_pointer(&ctx.author_id, url).await;
        }
        return Ok(SnapshotOutcome {
            unchanged: true,
            url,
            ..Default::default()
        });
    }

    let records = entries.len();
    let previous_chunks = previous
        .as_ref()
        .map(|p| p.chunks.as_slice())
        .unwrap_or(&[]);
    let plan = plan(entries, previous_chunks)?;
    let key = pin_derive::snapshot_key(&ctx.app_key);

    // An overflow chunk that went out last time with the same range and the same contents
    // keeps its object.
    let kept = |c: &PlannedChunk| {
        previous_chunks
            .iter()
            .find(|p| p.from == c.from && p.fp == c.fp && p.id.is_some() && p.url.is_some())
    };
    let mut sealed = Vec::new();
    let mut sealed_at = Vec::new();
    for (i, chunk) in plan.chunks.iter().enumerate() {
        if chunk.inline || kept(chunk).is_some() {
            continue;
        }
        let json =
            serde_json::to_string(&chunk.entries).map_err(|e| format!("snapshot encode: {e}"))?;
        sealed.push(pin_crypto::encrypt(&key, json.as_bytes())?.into_bytes());
        sealed_at.push(i);
    }
    let uploaded = if sealed.is_empty() {
        Vec::new()
    } else {
        ctx.sia
            .upload_items_packed(sealed, None)
            .await
            .map_err(|e| format!("snapshot chunks upload: {e}"))?
    };

    let mut table = Vec::with_capacity(plan.chunks.len());
    for (i, chunk) in plan.chunks.iter().enumerate() {
        let (id, url) = if chunk.inline {
            (None, None)
        } else if let Some(at) = sealed_at.iter().position(|&j| j == i) {
            (
                Some(uploaded[at].id.clone()),
                Some(uploaded[at].item_url.clone()),
            )
        } else {
            let held = kept(chunk).expect("a chunk not uploaded was kept");
            (held.id.clone(), held.url.clone())
        };
        table.push(ChunkRef {
            from: chunk.from.clone(),
            fp: chunk.fp.clone(),
            id,
            url,
        });
    }

    let first = FirstObject {
        entries: plan
            .core
            .iter()
            .chain(
                plan.chunks
                    .iter()
                    .filter(|c| c.inline)
                    .flat_map(|c| c.entries.iter()),
            )
            .collect(),
        chunks: table.iter().filter_map(|c| c.url.as_deref()).collect(),
    };
    let json = serde_json::to_string(&first).map_err(|e| format!("snapshot encode: {e}"))?;
    let ciphertext = pin_crypto::encrypt(&key, json.as_bytes())?;
    // TAGGED, so the object says what it is. Everything else that knows this object is
    // a snapshot is a pointer with a battery: the publish state below travels in the
    // doc a fresh device does not have yet, and the locator it publishes ages off
    // Mainline about two hours after the last instance stops republishing it. The scope
    // itself outlives both, and the tag is what makes it readable — the metadata is
    // opened by the same walk the storage meter already runs, so finding this object
    // again costs no downloads. See `pin_derive::snapshot_tag`. Only the first object is
    // tagged: it is what a restore starts from, and it names the chunks.
    let uploaded_first = match ctx
        .sia
        .upload_item(
            ciphertext.into_bytes(),
            Some(pin_derive::snapshot_tag(&fingerprint)),
            None,
        )
        .await
    {
        Ok(up) => up,
        Err(e) => {
            // The chunks went up for a first object that did not, so nothing names them.
            // Give them back here rather than leave objects no record knows about.
            if !uploaded.is_empty() {
                crate::reclaim(
                    &ctx.sia,
                    uploaded.iter().map(|u| u.id.clone()).collect(),
                    "snapshot",
                )
                .await;
            }
            return Err(format!("snapshot upload: {e}"));
        }
    };

    // Record before advertising, and advertise before reclaiming. Each step is only
    // safe once the one before it landed: a pointer to bytes that didn't upload names
    // nothing, and an object reclaimed before its replacement is pointed at is a
    // snapshot nobody can read.
    let external = table.iter().filter(|c| c.id.is_some()).count();
    let mut superseded = Vec::new();
    if let Some(p) = &previous {
        if !p.id.is_empty() && p.id != uploaded_first.id {
            superseded.push(p.id.clone());
        }
        for old in p.chunks.iter().filter_map(|c| c.id.as_ref()) {
            if !table.iter().any(|c| c.id.as_ref() == Some(old)) {
                superseded.push(old.clone());
            }
        }
    }
    write_published(
        &ctx.doc,
        ctx.author_id,
        &published_key,
        rkey,
        &SnapshotState {
            id: uploaded_first.id.clone(),
            url: Some(uploaded_first.item_url.clone()),
            older_id: previous.as_ref().map(|p| p.id.clone()),
            fp: Some(fingerprint),
            chunks: table,
        },
    )
    .await;
    if let Some(ledger) = &ledger {
        ledger.forget_absent(&holds).await;
    }
    // Where the next session on this device starts its restore (`crate::restore`).
    crate::restore::cache_pointer(&ctx.author_id, &uploaded_first.item_url).await;

    // A FAST PATH to what was just uploaded, and no longer the way back to it. The tag
    // above is what a device holding only the recovery phrase follows, by walking this
    // identity's own scope — which costs what the account has ever done, where this costs
    // one resolve. That difference is the whole reason it is still published; its lapsing
    // is now a slower boot rather than an unreachable account.
    let seed = pin_derive::settings_locator_seed(&ctx.app_key);
    let txt = pin_pkarr::chunk_txt(SETTINGS_POINTER_PREFIX, &uploaded_first.item_url);
    let published = pin_pkarr::publish(&seed, &txt).await.is_ok();

    // The superseded first object and every chunk object the new table no longer names.
    // Reclaimed at once, as the snapshot always was; a reader still holding the old
    // pointer reads `unknown` and retries.
    let pruned = !superseded.is_empty()
        && crate::reclaim(&ctx.sia, superseded, "snapshot")
            .await
            .deleted
            > 0;

    Ok(SnapshotOutcome {
        unchanged: false,
        records,
        chunks: external,
        chunks_uploaded: uploaded.len(),
        url: Some(uploaded_first.item_url),
        published,
        pruned,
    })
}

/// Lay the doc out for one save, at the production sizes. See `plan_within`.
fn plan(entries: Vec<SnapshotEntry>, previous: &[ChunkRef]) -> Result<Plan, String> {
    plan_within(entries, previous, FIRST_OBJECT_BYTES, CHUNK_BYTES)
}

/// Lay the doc out: core apart, the index in key order cut into chunks, and as many leading
/// chunks inlined into the first object as fit in `first_bytes`.
///
/// STABLE across saves, which is the whole point of chunking: the index is sorted into the
/// ranges the last save used (`previous`), so a record nothing touched lands where it was,
/// and a range none of whose records moved hashes the same and keeps its object. A range
/// that grows past `chunk_bytes` splits in half; one that empties disappears, and the keys
/// it covered fall into the range before it. Sizes are measured as `encrypt` will seal
/// them.
///
/// Inlining takes a CONTIGUOUS prefix and stops at the first chunk that does not fit, so
/// core growing past a boundary moves one chunk out to an object of its own rather than
/// reshuffling which chunks are inline.
fn plan_within(
    entries: Vec<SnapshotEntry>,
    previous: &[ChunkRef],
    first_bytes: usize,
    chunk_bytes: usize,
) -> Result<Plan, String> {
    let (mut index, core): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|e| INDEX_COLLECTIONS.contains(&e.c.as_str()));
    index.sort_by_key(sort_key);

    let mut ranges: Vec<(String, Vec<SnapshotEntry>)> = if previous.is_empty() {
        vec![(String::new(), Vec::new())]
    } else {
        previous
            .iter()
            .map(|c| (c.from.clone(), Vec::new()))
            .collect()
    };
    ranges.sort_by(|a, b| a.0.cmp(&b.0));
    for entry in index {
        let key = sort_key(&entry);
        // The last range starting at or before this key. A key below every boundary goes in
        // the first range, whose lower bound is open.
        let at = ranges
            .partition_point(|(from, _)| from.as_str() <= key.as_str())
            .saturating_sub(1);
        ranges[at].1.push(entry);
    }

    let mut cut = Vec::new();
    for (from, entries) in ranges {
        if !entries.is_empty() {
            split_into(&mut cut, from, entries, chunk_bytes)?;
        }
    }

    // What the first object holds besides the inlined chunks: core, the JSON around the
    // entries, and room for a URL per chunk that might go out on its own.
    let mut plain = json_len(&core)? + 32 + cut.len() * URL_ALLOWANCE;
    let mut inlining = true;
    let mut chunks = Vec::with_capacity(cut.len());
    for (from, entries) in cut {
        let json = serde_json::to_string(&entries).map_err(|e| format!("snapshot encode: {e}"))?;
        let inline = inlining && pin_crypto::encrypted_len(plain + json.len()) <= first_bytes;
        if inline {
            plain += json.len();
        } else {
            inlining = false;
        }
        chunks.push(PlannedChunk {
            from,
            fp: pin_crypto::content_hash(json.as_bytes()),
            entries,
            inline,
        });
    }
    Ok(Plan { core, chunks })
}

/// Cut one range into chunks no bigger than `chunk_bytes` sealed, by halving. A single
/// record bigger than that stays a chunk of its own.
fn split_into(
    out: &mut Vec<(String, Vec<SnapshotEntry>)>,
    from: String,
    mut entries: Vec<SnapshotEntry>,
    chunk_bytes: usize,
) -> Result<(), String> {
    if entries.len() > 1 && pin_crypto::encrypted_len(json_len(&entries)?) > chunk_bytes {
        let upper = entries.split_off(entries.len() / 2);
        let upper_from = sort_key(&upper[0]);
        split_into(out, from, entries, chunk_bytes)?;
        split_into(out, upper_from, upper, chunk_bytes)?;
    } else {
        out.push((from, entries));
    }
    Ok(())
}

/// Where a record sorts in the index, and how a chunk's `from` is spelled.
fn sort_key(entry: &SnapshotEntry) -> String {
    format!("{}/{}", entry.c, entry.k)
}

fn json_len(entries: &[SnapshotEntry]) -> Result<usize, String> {
    serde_json::to_string(entries)
        .map(|j| j.len())
        .map_err(|e| format!("snapshot encode: {e}"))
}

/// The fingerprint a pass compares against, over every record EXCEPT publish state.
///
/// A SELF-EXCLUDING CHECKSUM, the same construction TCP zeroes its checksum field for and
/// X.509 signs `tbsCertificate` for: the thing carrying the checksum cannot be inside it.
/// Publishing writes `published/<rkey>` — the object id, the generation it supersedes, and
/// this very fingerprint — so a hash that covered publish state would be a hash of a value
/// derived from itself. There is no fixed point, and the loop re-uploaded every ~17s
/// forever: hash, upload, record the hash, observe that recording it changed the doc.
///
/// The rule, stated so the next collection lands on the right side of it: THE FINGERPRINT
/// MUST EXCLUDE EVERYTHING THE ACT OF PUBLISHING MUTATES, or publishing is its own
/// trigger. That is the whole record and not merely its `fp` field — the object ids move
/// on every pass too, so omitting only the hash would spin just as fast on those.
///
/// Publish state is still MIRRORED; it is only excluded from the comparison. A restored
/// device keeps its reclaim pointers, and two snapshots differing only in publish state
/// hash alike — which is exactly what a checksum that excludes itself means, and is why
/// this is the standard shape rather than a carve-out.
///
/// One field is dropped for a DIFFERENT reason — see `covered_value`. Publish state moves
/// because we published; an instance's `at` moves because time passed. Both are noise the
/// hash should not see, but they are not the same rule, and a third collection should be
/// judged against whichever it actually resembles rather than added to a list.
///
/// Substance still triggers a pass: a manifest lives in `channel/<id>` and settings in
/// `settings/self`, both covered here.
///
/// SORTED, so the answer never depends on the order the doc happened to stream records in.
/// An ordering that varied between passes would be a second way to see a change that
/// wasn't one, and it would look exactly like the bug this function exists to fix.
fn fingerprint_of(entries: &[SnapshotEntry]) -> Result<String, String> {
    let mut covered: Vec<SnapshotEntry> = entries
        .iter()
        .filter(|e| e.c != pin_derive::PUBLISHED_COLLECTION)
        .map(|e| SnapshotEntry {
            c: e.c.clone(),
            k: e.k.clone(),
            v: covered_value(e),
        })
        .collect();
    covered.sort_by(|a, b| (&a.c, &a.k).cmp(&(&b.c, &b.k)));
    let json = serde_json::to_string(&covered).map_err(|e| format!("snapshot encode: {e}"))?;
    Ok(pin_crypto::content_hash(json.as_bytes()))
}

/// A record's value as the fingerprint sees it — verbatim, except that an instance
/// registration's `at` is dropped.
///
/// `at` is a LIVENESS heartbeat and nothing else. Its one consumer is `live_instances`,
/// which keeps registrations under an hour old so `identity` advertises only endpoints a
/// peer could actually reach — so it is rewritten every 15 minutes whether or not anything
/// about this instance moved, and covering it made a timer re-upload the whole doc ~96
/// times a day.
///
/// It is also the one field that cannot survive the trip it would be making. A snapshot
/// restored more than an hour later has every `at` aged out and pruned; restored sooner,
/// the instances are still running and re-registering, so the doc already carries the
/// live value. Either way the mirrored heartbeat is never what answers.
///
/// The REST of the record stays covered, which is the point of cutting at the field rather
/// than the collection: a new instance appearing or an endpoint's home relay moving is
/// real news about where this identity can be reached, and still takes a snapshot.
///
/// Plaintext, so this can read it — the registration is written unsealed (its rkey is the
/// node id, already in the clear). An unparseable value falls through verbatim: that costs
/// the redundant uploads this exists to stop, where guessing at a shape we don't recognise
/// could drop a field that mattered.
fn covered_value(entry: &SnapshotEntry) -> String {
    if entry.c != pin_derive::INSTANCE_COLLECTION {
        return entry.v.clone();
    }
    let stripped = pin_crypto::b64_decode(&entry.v)
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|mut value| {
            value.as_object_mut()?.remove("at");
            serde_json::to_vec(&value).ok()
        });
    match stripped {
        Some(bytes) => pin_crypto::b64_encode(&bytes),
        None => entry.v.clone(),
    }
}

/// Whether the doc is already mirrored — the guard that keeps a quiet pass free.
///
/// The fingerprint lives in the publish state rather than in memory precisely so this
/// answers correctly after a restart: a loop that forgot would re-upload an unchanged
/// doc on every launch, mint an object, publish a record, and reclaim the one it just
/// replaced, all for a document nobody touched.
///
/// No recorded fingerprint means mirror it. That covers a first run and an identity
/// whose publish state predates the field, and erring the other way would leave a
/// snapshot that never gets taken.
fn already_mirrored(recorded: Option<&str>, current: &str) -> bool {
    recorded == Some(current)
}

/// Every record in the doc, in the snapshot's wire shape.
///
/// Keys that aren't record keys are skipped rather than failing the pass: a whole-doc
/// snapshot shouldn't be lost over one stray key.
async fn read_all(ctx: &SnapshotContext) -> Result<Vec<SnapshotEntry>, String> {
    let mut stream = Box::pin(
        ctx.doc
            .get_many(Query::all().build())
            .await
            .map_err(|e| format!("list doc: {e}"))?,
    );
    let mut keys = Vec::new();
    while let Some(res) = stream.next().await {
        let entry = res.map_err(|e| format!("list doc: {e}"))?;
        if let Some(parsed) = RecordKey::parse(&String::from_utf8_lossy(entry.key())) {
            keys.push(parsed);
        }
    }

    let mut entries = Vec::with_capacity(keys.len());
    for key in keys {
        let Some(value) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &key.collection,
            &key.rkey,
        )
        .await?
        else {
            continue;
        };
        entries.push(SnapshotEntry {
            c: key.collection,
            k: key.rkey,
            v: pin_crypto::b64_encode(&value),
        });
    }
    Ok(entries)
}

/// Collections whose writes do not wake the snapshot. They wait for the cadence, or for
/// any other write, whose upload carries them too.
///
/// What a re-read of the network or the crawl puts back: the crawl's index and its marks,
/// cached manifests of watched channels, caches of other people's counts and
/// conversations, channel-doc namespaces, and what this identity has looked at — which is
/// not re-readable, but which loses only a few minutes of "where I looked" to a crash.
/// These are the writes that grow with how hard the Curator reads, and every upload is the
/// WHOLE doc, so waking on them uploads the doc every few seconds while reading is busy.
///
/// The list names what may wait, so anything unlisted is prompt: forgetting a collection
/// here costs an upload, never a delay to something that cannot be read back — a like,
/// a comment, a settings change, or a stranger's knocked record, which exists nowhere else.
const DEFERRED: [&str; 14] = [
    pin_derive::DIRECTORY_COLLECTION,
    pin_derive::SIGHTING_COLLECTION,
    pin_derive::HELD_PACKET_COLLECTION,
    crate::SUB_COLLECTION,
    pin_derive::TALLY_COLLECTION,
    pin_derive::THREAD_COLLECTION,
    pin_derive::DOC_CAP_COLLECTION,
    pin_derive::CRAWL_COLLECTION,
    pin_derive::PULL_COLLECTION,
    pin_derive::TALLY_PULL_COLLECTION,
    pin_derive::THREAD_PULL_COLLECTION,
    pin_derive::COMMENT_CRAWL_COLLECTION,
    pin_derive::MENTION_SCAN_COLLECTION,
    pin_derive::MENTION_SWEEP_COLLECTION,
];

/// Whether a doc event should bring the next snapshot forward: a write, local or synced
/// in from another instance, to a collection not in [`DEFERRED`].
fn wakes_snapshot(event: &LiveEvent) -> bool {
    let key = match event {
        LiveEvent::InsertLocal { entry } => entry.key(),
        LiveEvent::InsertRemote { entry, .. } => entry.key(),
        _ => return false,
    };
    let key = String::from_utf8_lossy(key);
    !DEFERRED
        .iter()
        .any(|c| key.starts_with(&pin_derive::collection_prefix(c)))
}

/// Snapshot when the doc moves, and on a cadence regardless — forever.
///
/// Woken by the doc's own change stream so a write is mirrored promptly, then held for
/// `settle` so a burst (a channel pin fans out one write per item) costs one upload
/// rather than one each. Writes to [`DEFERRED`] collections do not wake it; they ride the
/// next upload, which the cadence brings at the latest. The cadence is also the backstop
/// for a signal that never arrives.
///
/// Returned rather than spawned, for the same reason the other loops are: the caller
/// owns the executor.
pub async fn run_snapshot_loop(
    ctx: SnapshotContext,
    cadence: Duration,
    settle: Duration,
    on_pass: impl Fn(Result<SnapshotOutcome, String>),
) -> ! {
    // Read without pause beside the loop, so the doc never waits on a pass; see `drain`.
    let (drain, pump, events) = crate::drain::drain("curator snapshot");
    match ctx.doc.subscribe().await {
        Ok(stream) => drain.add(Box::pin(stream)),
        Err(e) => {
            log::warn!("curator snapshot: no doc events ({e}); it wakes on its cadence alone")
        }
    }
    let mut events = Some(Box::pin(events));
    let run = async {
        loop {
            on_pass(snapshot_once(&ctx).await);

            // Wait for something to change, or for the cadence to come round. A doc whose
            // stream is unavailable falls back to the cadence alone, which is slower but
            // never wrong.
            match events.as_mut() {
                Some(stream) => {
                    // Events that do not wake it are read and passed over without restarting
                    // the cadence, so a deferred write waits at most one cadence.
                    let woken = async {
                        loop {
                            match stream.next().await {
                                Some(Ok(event)) if wakes_snapshot(&event) => break,
                                Some(Ok(_)) => continue,
                                Some(Err(e)) => {
                                    log::warn!(
                                        "curator snapshot: a doc event arrived as an error: {e}"
                                    );
                                    break;
                                }
                                // No more events: only the cadence wakes it from here.
                                None => std::future::pending::<()>().await,
                            }
                        }
                        n0_future::time::sleep(settle).await;
                    };
                    n0_future::future::race(woken, n0_future::time::sleep(cadence)).await;
                }
                None => n0_future::time::sleep(cadence).await,
            }
        }
    };
    n0_future::future::race(pump, run).await;
    unreachable!("the pump and the loop both run forever")
}

#[cfg(test)]
mod tests {
    /// THE FIRST OBJECT THIS WRITES IS THE ONE `crate::restore` READS. The field names are
    /// a contract nothing else checks: a rename here produces a snapshot that restores
    /// nothing, and both sides pass their own tests.
    #[test]
    fn the_restore_reads_the_first_object_as_written() {
        let core = super::SnapshotEntry {
            c: "endorse".into(),
            k: "a".into(),
            v: pin_crypto::b64_encode(b"like"),
        };
        let first = super::FirstObject {
            entries: vec![&core],
            chunks: vec!["sia://chunk"],
        };
        let key = [7u8; 32];
        let sealed =
            pin_crypto::encrypt(&key, serde_json::to_string(&first).unwrap().as_bytes()).unwrap();
        match crate::restore::read_first(Ok(sealed.into_bytes()), &key, "test", None) {
            crate::restore::Read::Got { first, .. } => {
                assert_eq!(first.chunks, vec!["sia://chunk".to_string()]);
                let e = &first.entries[0];
                assert_eq!((e.c.as_str(), e.k.as_str()), ("endorse", "a"));
                assert_eq!(pin_crypto::b64_decode(&e.v).unwrap(), b"like");
            }
            _ => panic!("the restore did not read what the snapshot wrote"),
        }
    }

    use super::*;
    use crate::testnet::{synced, wrote};
    use crate::PublishedState;

    /// WHAT THE CRAWL READS WAITS FOR THE CADENCE; WHAT CANNOT BE READ BACK DOES NOT.
    ///
    /// Every upload is the whole doc, so waking on the writes that grow with reading
    /// uploads it every few seconds while reading is busy. Those wait; this identity's own
    /// acts, and records strangers knocked in, which exist nowhere else, still go out at once.
    #[test]
    fn reading_waits_for_the_cadence_and_acting_does_not() {
        for deferred in [
            "directory/did:dht:x",
            "sighting/channel:abc",
            "sub/abc",
            "tally/abc:def",
            "thread/abc:def",
            "doc-cap/abc",
            "crawl/did:dht:x",
            "pull/abc",
            "tally-pull/abc",
            "thread-pull/abc",
            "comment-crawl/did:dht:x",
            "mention-scan/abc",
            "mention-sweep/self",
        ] {
            assert!(!wakes_snapshot(&wrote(deferred)), "{deferred} waits");
            assert!(
                !wakes_snapshot(&synced(deferred)),
                "{deferred} waits when synced"
            );
        }
        for prompt in [
            "settings/self",
            "endorse/like:abc",
            "comment/abc:1",
            "channel/abc",
            "membership/abc",
            "engagement-log/abc:like:did:dht:x",
            "comment-log/abc:1:did:dht:x",
            "receipt/engagement-log:abc",
            "mention-pending/abc",
            "published/directory",
        ] {
            assert!(wakes_snapshot(&wrote(prompt)), "{prompt} is prompt");
            assert!(
                wakes_snapshot(&synced(prompt)),
                "{prompt} is prompt when synced"
            );
        }
    }

    /// A deferred collection's name is matched with its separator, so a collection whose
    /// name merely starts like one is not deferred with it.
    #[test]
    fn only_the_deferred_collection_itself_waits() {
        assert!(wakes_snapshot(&wrote("subscriber/abc")));
        assert!(wakes_snapshot(&wrote("tallying/abc")));
    }

    /// Swarm churn is no write.
    #[test]
    fn events_that_are_not_writes_do_not_wake_it() {
        let peer = iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap();
        assert!(!wakes_snapshot(&LiveEvent::NeighborUp(peer)));
    }

    #[test]
    fn the_entry_shape_is_the_one_the_frontend_reads() {
        // Captured by RUNNING `lib/docsMirror.ts`'s writer, which is now only a
        // reader — not written by hand from reading it. A
        // rename here wouldn't error — it would produce a snapshot that restores
        // nothing, on the one artifact that stands between a recovery phrase and an
        // account.
        let entry = SnapshotEntry {
            c: "settings".into(),
            k: "self".into(),
            v: pin_crypto::b64_encode(b"hi"),
        };
        assert_eq!(
            serde_json::to_string(&vec![entry]).unwrap(),
            r#"[{"c":"settings","k":"self","v":"aGk="}]"#
        );
    }

    #[tokio::test]
    async fn the_keep_alive_can_find_what_the_snapshot_recorded() {
        // The settings locator is the pointer a device holding only the recovery phrase
        // follows to find the account, and between snapshots the keep-alive loop is the
        // only thing that republishes it before it ages off Mainline. It reads
        // `PUBLISHED_SETTINGS_RKEY`; this module wrote `channel:settings` for as long as
        // both existed. Nothing errored -- the read found no record, which is a state the
        // keep-alive is right to tolerate (`SettingsLocator::Unknown`, "nothing published
        // yet"), so it skipped the republish on every pass and said so in a log line
        // nobody was reading.
        //
        // A round trip rather than an assertion about the constant: the write takes its
        // rkey from the writer's own code, and the read is the keep-alive's own reader.
        // Two spellings of one record pass any test that names the key twice.
        let world = crate::testnet::World::new();
        let id = crate::testnet::Identity::new(&world, 11).await;
        let published_key = pin_derive::published_key(&id.app_key);

        write_published(
            &id.doc,
            id.author_id,
            &published_key,
            settings_rkey(),
            &PublishedState {
                id: "obj-1".into(),
                url: Some("sia://snapshot".into()),
                older_id: None,
                fp: Some("H0".into()),
            },
        )
        .await;

        let ctx = crate::keepalive::KeepAliveContext {
            doc: id.doc.clone(),
            blobs: id.blobs.clone(),
            author_id: id.author_id,
            app_key: id.app_key,
        };
        let found =
            crate::keepalive::read_published_url(&ctx, &published_key, PUBLISHED_SETTINGS_RKEY)
                .await;

        assert_eq!(found.as_deref(), Some("sia://snapshot"));
    }

    #[test]
    fn an_unchanged_doc_is_not_re_uploaded() {
        assert!(already_mirrored(Some("cid-1"), "cid-1"));
        assert!(!already_mirrored(Some("cid-1"), "cid-2"));
        // No record yet: a first run, or publish state written before the field
        // existed. Mirror it — a snapshot taken twice costs an object; one never
        // taken costs the account.
        assert!(!already_mirrored(None, "cid-1"));
    }

    fn entry(c: &str, k: &str, v: &str) -> SnapshotEntry {
        SnapshotEntry {
            c: c.into(),
            k: k.into(),
            v: v.into(),
        }
    }

    #[test]
    fn publishing_does_not_change_the_fingerprint_it_records() {
        // THE regression. A pass hashes the doc, uploads, then writes the object id, the
        // superseded generation and this very hash into `published/…`. If that write is
        // covered, the next pass sees a doc that differs BECAUSE it recorded the hash —
        // no fixed point exists, and the loop re-uploads forever (observed: every ~17s).
        let before = vec![
            entry("settings", "self", "sealed-settings"),
            entry("published", "settings", r#"{"id":"X","fp":"H0"}"#),
        ];
        let after = vec![
            entry("settings", "self", "sealed-settings"),
            // What publishing writes: new object, new supersession, new hash.
            entry(
                "published",
                "settings",
                r#"{"id":"Y","older":"X","fp":"H1"}"#,
            ),
        ];
        assert_eq!(
            fingerprint_of(&before).unwrap(),
            fingerprint_of(&after).unwrap()
        );
    }

    #[test]
    fn omitting_only_the_hash_field_would_not_have_been_enough() {
        // Worth pinning as its own case, because the obvious reading of a self-excluding
        // checksum is "leave out the hash" — and here that still spins. The record also
        // carries the object ids, and publishing moves those on every pass, so the unit
        // to omit is the RECORD, not the field.
        let a = vec![entry("published", "settings", r#"{"id":"X"}"#)];
        let b = vec![entry("published", "settings", r#"{"id":"Y","older":"X"}"#)];
        assert_eq!(fingerprint_of(&a).unwrap(), fingerprint_of(&b).unwrap());
    }

    #[test]
    fn a_real_change_still_triggers_a_pass() {
        // The other half, and the one that would make this fix a data-loss bug rather
        // than a performance one: excluding too much would leave real edits unmirrored.
        let before = vec![entry("settings", "self", "sealed-v1")];
        let after = vec![entry("settings", "self", "sealed-v2")];
        assert_ne!(
            fingerprint_of(&before).unwrap(),
            fingerprint_of(&after).unwrap()
        );

        // A new channel is substance too, not bookkeeping.
        let added = vec![
            entry("settings", "self", "sealed-v1"),
            entry("channel", "abc", "sealed-manifest"),
        ];
        assert_ne!(
            fingerprint_of(&before).unwrap(),
            fingerprint_of(&added).unwrap()
        );
    }

    fn instance(node: &str, at: u64, relay: Option<&str>) -> SnapshotEntry {
        let json = serde_json::json!({
            "at": at,
            "durable": true,
            "relay": relay,
        });
        entry(
            "instance",
            node,
            &pin_crypto::b64_encode(&serde_json::to_vec(&json).unwrap()),
        )
    }

    #[test]
    fn a_heartbeat_alone_does_not_take_a_snapshot() {
        // `at` is rewritten every 15 minutes whether or not anything moved, and covering
        // it made a timer re-upload the whole doc ~96 times a day.
        let before = vec![instance("node-a", 1_700_000_000, Some("https://relay/"))];
        let after = vec![instance("node-a", 1_700_000_900, Some("https://relay/"))];
        assert_eq!(
            fingerprint_of(&before).unwrap(),
            fingerprint_of(&after).unwrap()
        );
    }

    #[test]
    fn everything_about_an_instance_except_its_heartbeat_still_does() {
        // The half that makes this a field cut rather than a collection cut. A relay that
        // moved or an instance that appeared is real news about where this identity can be
        // reached, and excluding the whole collection would have lost both.
        let base = vec![instance("node-a", 1_700_000_000, Some("https://relay/"))];

        let moved_relay = vec![instance("node-a", 1_700_000_000, Some("https://other/"))];
        assert_ne!(
            fingerprint_of(&base).unwrap(),
            fingerprint_of(&moved_relay).unwrap()
        );

        let joined = vec![
            instance("node-a", 1_700_000_000, Some("https://relay/")),
            instance("node-b", 1_700_000_000, Some("https://relay/")),
        ];
        assert_ne!(
            fingerprint_of(&base).unwrap(),
            fingerprint_of(&joined).unwrap()
        );

        // And a relay that moved is still seen when the heartbeat moved in the same pass,
        // which is the ordinary case — both fields change on one write.
        let both = vec![instance("node-a", 1_700_000_900, Some("https://other/"))];
        assert_ne!(
            fingerprint_of(&base).unwrap(),
            fingerprint_of(&both).unwrap()
        );
    }

    #[test]
    fn an_unreadable_instance_record_is_covered_verbatim() {
        // Falls toward redundant uploads rather than toward dropping a field we failed to
        // recognise — the same direction the denylist errs in.
        let a = vec![entry("instance", "node-a", "not-base64-json")];
        let b = vec![entry("instance", "node-a", "something-else")];
        assert_ne!(fingerprint_of(&a).unwrap(), fingerprint_of(&b).unwrap());
    }

    #[test]
    fn only_an_instance_records_at_is_dropped() {
        // `at` is not a reserved word anywhere else. A record in another collection that
        // happens to carry one is substance, and losing it would be silent.
        let payload = pin_crypto::b64_encode(br#"{"at":1,"body":"x"}"#);
        let other = pin_crypto::b64_encode(br#"{"at":2,"body":"x"}"#);
        let a = vec![entry("comment", "c1", &payload)];
        let b = vec![entry("comment", "c1", &other)];
        assert_ne!(fingerprint_of(&a).unwrap(), fingerprint_of(&b).unwrap());
    }

    #[test]
    fn the_order_records_arrive_in_does_not_change_the_answer() {
        // The doc streams records; relying on that order would be a second way to see a
        // change that wasn't one, and it would present exactly as the bug above.
        let one = vec![
            entry("channel", "b", "2"),
            entry("settings", "self", "1"),
            entry("channel", "a", "3"),
        ];
        let other = vec![
            entry("settings", "self", "1"),
            entry("channel", "a", "3"),
            entry("channel", "b", "2"),
        ];
        assert_eq!(
            fingerprint_of(&one).unwrap(),
            fingerprint_of(&other).unwrap()
        );
    }

    #[test]
    fn base64_matches_what_javascript_writes() {
        // Standard alphabet, padded — captured from the same run. This is `btoa`'s
        // output, and what every snapshot written before this loop existed used; a
        // padding or alphabet difference would decode to the wrong bytes rather than
        // fail loudly.
        assert_eq!(pin_crypto::b64_encode(&[0xff, 0xfe, 0xfd]), "//79");
        assert_eq!(pin_crypto::b64_encode(b"a"), "YQ==");
        assert_eq!(pin_crypto::b64_decode("YQ==").as_deref(), Some(&b"a"[..]));
    }

    // -- the layout ------------------------------------------------------------------

    /// A record of `bytes` value bytes in `c`, sortable by `k`.
    fn sized(c: &str, k: &str, bytes: usize) -> SnapshotEntry {
        entry(c, k, &"v".repeat(bytes))
    }

    /// What a save would record: inlined chunks with no object, the rest with one each.
    fn table_of(plan: &Plan) -> Vec<ChunkRef> {
        plan.chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ChunkRef {
                from: c.from.clone(),
                fp: c.fp.clone(),
                id: (!c.inline).then(|| format!("obj-{i}")),
                url: (!c.inline).then(|| format!("sia://obj-{i}")),
            })
            .collect()
    }

    fn index_of(n: usize, bytes: usize) -> Vec<SnapshotEntry> {
        (0..n)
            .map(|i| sized("directory", &format!("did:dht:{i:04}"), bytes))
            .collect()
    }

    /// Everything a restore puts back: core, every chunk. Nothing is lost or doubled by
    /// laying it out.
    #[test]
    fn the_layout_carries_every_record_once() {
        let mut entries = index_of(200, 1_000);
        entries.push(entry("settings", "self", "s"));
        entries.push(sized("sighting", "channel:abc", 500));
        entries.push(entry("endorse", "like:abc", "e"));
        let plan = plan_within(entries.clone(), &[], 40_000, 20_000).unwrap();

        let mut laid: Vec<SnapshotEntry> = plan
            .core
            .iter()
            .chain(plan.chunks.iter().flat_map(|c| c.entries.iter()))
            .cloned()
            .collect();
        laid.sort_by_key(sort_key);
        entries.sort_by_key(sort_key);
        assert_eq!(laid, entries);
    }

    /// Core is never chunked and never cut to fit, however little room is left: the loops
    /// that publish current state start once the first object is back, so all of core has
    /// to be in it.
    #[test]
    fn core_stays_whole_in_the_first_object() {
        let mut entries = index_of(50, 1_000);
        entries.push(sized("settings", "self", 100_000));
        entries.push(sized("endorse", "like:abc", 100));
        let plan = plan_within(entries, &[], 10_000, 20_000).unwrap();

        assert_eq!(plan.core.len(), 2);
        assert!(
            plan.chunks.iter().all(|c| !c.inline),
            "no room left to inline"
        );
        assert!(plan
            .chunks
            .iter()
            .flat_map(|c| c.entries.iter())
            .all(|e| INDEX_COLLECTIONS.contains(&e.c.as_str())));
    }

    /// The index fills the first object in key order, a contiguous prefix of chunks, up to
    /// what fits sealed.
    #[test]
    fn the_first_object_fills_with_a_prefix_of_the_index() {
        let entries = index_of(200, 1_000);
        let first = 60_000;
        let plan = plan_within(entries, &[], first, 20_000).unwrap();

        let inline = plan.chunks.iter().take_while(|c| c.inline).count();
        assert!(inline > 0 && inline < plan.chunks.len());
        assert!(plan.chunks[inline..].iter().all(|c| !c.inline));
        let filled: usize = plan.chunks[..inline]
            .iter()
            .map(|c| serde_json::to_string(&c.entries).unwrap().len())
            .sum();
        assert!(pin_crypto::encrypted_len(filled) <= first);
        for c in &plan.chunks {
            assert!(pin_crypto::encrypted_len(json_len(&c.entries).unwrap()) <= 20_000);
        }
    }

    /// Inlining stops at the first chunk that does not fit, even when a later, smaller one
    /// would: a chunk moving in and out of the first object as core grows and shrinks
    /// would upload it again each time.
    #[test]
    fn inlining_stops_at_the_first_chunk_that_does_not_fit() {
        let entries = vec![
            sized("directory", "a", 1_000),
            sized("directory", "b", 50_000),
            sized("directory", "c", 1_000),
        ];
        let ranges: Vec<ChunkRef> = ["", "directory/b", "directory/c"]
            .iter()
            .map(|from| ChunkRef {
                from: (*from).into(),
                fp: String::new(),
                id: None,
                url: None,
            })
            .collect();
        let plan = plan_within(entries, &ranges, 20_000, 100_000).unwrap();
        let inline: Vec<bool> = plan.chunks.iter().map(|c| c.inline).collect();
        assert_eq!(inline, vec![true, false, false]);
    }

    /// THE POINT OF CHUNKING: a save after one record moved changes one chunk, and every
    /// other chunk keeps the range and the fingerprint that let it keep its object.
    #[test]
    fn one_record_moving_changes_one_chunk() {
        let entries = index_of(200, 1_000);
        let before = plan_within(entries.clone(), &[], 30_000, 20_000).unwrap();
        let table = table_of(&before);

        let mut moved = entries;
        moved[120] = sized("directory", "did:dht:0120", 1_001);
        let after = plan_within(moved, &table, 30_000, 20_000).unwrap();

        assert_eq!(after.chunks.len(), before.chunks.len());
        let changed: Vec<usize> = after
            .chunks
            .iter()
            .zip(&before.chunks)
            .enumerate()
            .filter(|(_, (a, b))| a.from != b.from || a.fp != b.fp)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(changed.len(), 1, "changed: {changed:?}");
    }

    /// A record arriving goes into the range that covers it; the ranges either side keep
    /// their fingerprints. Splitting once a range outgrows a chunk is the only way the
    /// boundaries move.
    #[test]
    fn a_new_record_lands_in_the_range_that_covers_it() {
        let entries = index_of(200, 1_000);
        let before = plan_within(entries.clone(), &[], 30_000, 20_000).unwrap();
        let table = table_of(&before);

        let mut grown = entries;
        grown.push(sized("directory", "did:dht:0120a", 100));
        let after = plan_within(grown, &table, 30_000, 20_000).unwrap();

        let unchanged = after
            .chunks
            .iter()
            .filter(|a| table.iter().any(|t| t.from == a.from && t.fp == a.fp))
            .count();
        assert!(
            unchanged >= after.chunks.len() - 2,
            "{unchanged} of {}",
            after.chunks.len()
        );
    }

    /// A key that sorts below every boundary the last save used goes in the first range,
    /// whose lower bound is open — it is never dropped for having nowhere to go.
    #[test]
    fn a_key_below_every_boundary_goes_in_the_first_range() {
        let entries = index_of(200, 1_000);
        let table = table_of(&plan_within(entries.clone(), &[], 30_000, 20_000).unwrap());
        // Drop the first range's lower bound to something above the new key.
        let mut raised = table.clone();
        raised[0].from = "directory/did:dht:0001".into();

        let mut grown = entries;
        grown.push(sized("directory", "did:dht:", 10));
        let plan = plan_within(grown, &raised, 30_000, 20_000).unwrap();
        assert!(plan.chunks[0].entries.iter().any(|e| e.k == "did:dht:"));
    }

    /// A range whose every record went away disappears rather than lingering empty.
    #[test]
    fn an_emptied_range_disappears() {
        let entries = index_of(200, 1_000);
        let before = plan_within(entries.clone(), &[], 30_000, 20_000).unwrap();
        let table = table_of(&before);
        let last = before.chunks.last().unwrap();
        let gone: Vec<_> = last.entries.iter().map(sort_key).collect();

        let shrunk: Vec<_> = entries
            .into_iter()
            .filter(|e| !gone.contains(&sort_key(e)))
            .collect();
        let after = plan_within(shrunk, &table, 30_000, 20_000).unwrap();
        assert_eq!(after.chunks.len(), before.chunks.len() - 1);
        assert!(after.chunks.iter().all(|c| !c.entries.is_empty()));
    }

    /// An index that fits beside core is all inline: no chunk objects, one upload.
    #[test]
    fn a_small_index_is_entirely_inline() {
        let mut entries = index_of(20, 100);
        entries.push(entry("settings", "self", "s"));
        let laid = plan(entries, &[]).unwrap();
        assert!(laid.chunks.iter().all(|c| c.inline));
    }

    /// The first object's shape, which the restore's reader is written against.
    #[test]
    fn the_first_object_shape_is_the_one_the_frontend_reads() {
        let core = entry("settings", "self", "aGk=");
        let first = FirstObject {
            entries: vec![&core],
            chunks: vec!["sia://chunk"],
        };
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            r#"{"entries":[{"c":"settings","k":"self","v":"aGk="}],"chunks":["sia://chunk"]}"#
        );
    }

    /// The chunk table rides in the same publish state record the keep-alive and the boot
    /// cache read, and they still find the pointer in it.
    #[tokio::test]
    async fn the_chunk_table_leaves_the_pointer_readable() {
        let world = crate::testnet::World::new();
        let id = crate::testnet::Identity::new(&world, 12).await;
        let published_key = pin_derive::published_key(&id.app_key);
        write_published(
            &id.doc,
            id.author_id,
            &published_key,
            settings_rkey(),
            &SnapshotState {
                id: "obj-1".into(),
                url: Some("sia://snapshot".into()),
                chunks: vec![ChunkRef {
                    from: String::new(),
                    fp: "f".into(),
                    id: Some("obj-2".into()),
                    url: Some("sia://chunk".into()),
                }],
                ..Default::default()
            },
        )
        .await;

        let plain = crate::read_published(
            &id.doc,
            &id.blobs,
            id.author_id,
            &published_key,
            PUBLISHED_SETTINGS_RKEY,
        )
        .await
        .unwrap();
        assert_eq!(plain.url.as_deref(), Some("sia://snapshot"));
        let full: SnapshotState = crate::read_published_as(
            &id.doc,
            &id.blobs,
            id.author_id,
            &published_key,
            PUBLISHED_SETTINGS_RKEY,
        )
        .await
        .unwrap();
        assert_eq!(full.chunks.len(), 1);
    }
}
