//! Put the doc back from its Sia snapshot: the read half of `crate::snapshot`.
//!
//! A tab's doc is in memory, so every session starts empty; a fresh desktop install, or a
//! second identity on one, opens an empty store. Either way the snapshot is what holds this
//! identity's state, and until it is back the loops that publish CURRENT STATE must not run:
//! `identity` would republish a directory missing every endorsement (an absence there reads
//! as a withdrawal), `engagement` would fold from logs not yet back, and `snapshot` would
//! mirror the empty doc over the durable copy. So this keeps a [`Status`] those loops wait
//! on — core back for the first two, the index chunks too for the snapshot.
//!
//! FINDING THE SNAPSHOT IS A LADDER, cheapest first, and only the bottom rung is durable:
//! 1. a pointer cached on this device (a staging note the snapshot loop writes),
//! 2. the settings locator on the DHT, which ages off about two hours after the last
//!    instance stops republishing it,
//! 3. this identity's own Sia scope, walked for the newest object tagged as a snapshot.
//!
//! THREE ANSWERS, never two. `none` is having established that this identity has published
//! no snapshot; `unknown` is nobody answering. Only the second can be retried into an
//! answer, and reading it as the first is what nearly wiped an account: the loops would
//! publish an empty doc as this identity's state. A fourth, `outdated`, is a snapshot in a
//! shape this version does not read, which no retry will change.
//!
//! ADDITIVE: a record the doc already holds is left alone. Another instance of this identity
//! may have synced current state in before this ran, and a write here would outrank it. And
//! a record on the withdrawal ledger (`crate::withdrawn`) is not put back, since the snapshot
//! predates its withdrawal.

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, store::Query, AuthorId};
use n0_future::StreamExt as _;
use pin_derive::{RecordKey, SELF_RKEY, SETTINGS_POINTER_PREFIX};
use pin_pkarr::Lookup;

/// How many index chunks are downloaded at once. PROVISIONAL (2026-10-29): picked, not
/// measured — settle it once an index overflows into enough chunks to matter.
const CHUNK_READS: usize = 8;

/// Waits between attempts when the snapshot exists and would not read. Backs off to a
/// minute so a long outage is not a poll, and never stops: the alternative to eventually
/// reading is an instance that never publishes again.
const RETRY: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

/// Where this identity's snapshot can be found and read.
pub trait Durable {
    /// What the settings locator on the DHT answers.
    fn locator(&self) -> impl Future<Output = Lookup>;
    /// An object named by its share URL.
    fn download_url(&self, url: &str) -> impl Future<Output = Result<Vec<u8>, String>>;
    /// An object in this identity's own scope, by id.
    fn download_id(&self, id: &str) -> impl Future<Output = Result<Vec<u8>, String>>;
    /// Every object in this identity's scope, with its tag and when the indexer made it.
    /// Fails rather than answering short.
    fn list(&self) -> impl Future<Output = Result<Vec<pin_sia::PinnedObjectInfo>, String>>;
    /// Whether the indexer says this scope holds no content bytes. False when it will not
    /// say: an unanswered question is not an empty scope.
    fn holds_nothing(&self) -> impl Future<Output = bool>;
}

/// The network's answers: Sia for the objects, the DHT for the locator.
pub struct LiveDurable {
    pub sia: Arc<pin_sia::Session>,
    pub app_key: [u8; 32],
}

impl Durable for LiveDurable {
    async fn locator(&self) -> Lookup {
        let seed = pin_derive::settings_locator_seed(&self.app_key);
        let key = match pin_pkarr::public_key_from_seed(&seed) {
            Ok(key) => key,
            Err(e) => return Lookup::Unknown(e),
        };
        pin_pkarr::lookup(&key)
            .await
            .unwrap_or_else(Lookup::Unknown)
    }
    async fn download_url(&self, url: &str) -> Result<Vec<u8>, String> {
        self.sia.download_item(url).await
    }
    async fn download_id(&self, id: &str) -> Result<Vec<u8>, String> {
        self.sia.download_object_by_id(id).await
    }
    async fn list(&self) -> Result<Vec<pin_sia::PinnedObjectInfo>, String> {
        self.sia.list_pinned_objects().await
    }
    async fn holds_nothing(&self) -> bool {
        self.sia
            .account_snapshot()
            .await
            .is_ok_and(|a| a.raw_content_bytes == 0)
    }
}

/// One record in a snapshot, as `crate::snapshot` writes it.
#[derive(serde::Deserialize, Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) c: String,
    pub(crate) k: String,
    pub(crate) v: String,
}

/// The first object: all of core and as much index as fit, then the share URLs of the
/// index chunks that went out on their own.
#[derive(serde::Deserialize)]
pub(crate) struct First {
    pub(crate) entries: Vec<Entry>,
    pub(crate) chunks: Vec<String>,
}

/// What reading the snapshot established.
pub(crate) enum Read {
    Got { first: First, url: Option<String> },
    None,
    Unknown(String),
    Outdated(String),
}

/// What one attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Put back, every chunk included; how many records were missing and written.
    Restored { records: usize },
    /// This identity has published no snapshot — a new account. As restored as it can be.
    None,
    /// The snapshot was not read. `core` says whether the first object was put back before
    /// a chunk failed.
    Unknown { error: String, core: bool },
    /// Written in a shape this version does not read. No retry will change it.
    Outdated(String),
}

/// Where a restore stands, as the loops that wait on it and a client see it.
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Pending,
    Ready,
    Unknown,
    Outdated,
}

/// Where this identity's restore stands: core (the first object, which settings live in)
/// and the index chunks after it. The loops that publish current state wait on it.
pub struct Status {
    state: Mutex<View>,
    // Closed once ready, which wakes every waiter, present and future, at once.
    core: (async_channel::Sender<()>, async_channel::Receiver<()>),
    index: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

/// What a client reads of a restore.
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub core: Phase,
    pub index: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Status {
            state: Mutex::new(View {
                core: Phase::Pending,
                index: Phase::Pending,
                last_error: None,
            }),
            core: async_channel::unbounded(),
            index: async_channel::unbounded(),
        }
    }
}

impl Status {
    /// What a client reads.
    pub fn view(&self) -> View {
        self.state.lock().unwrap().clone()
    }

    /// Wait until core is back.
    pub async fn core_back(&self) {
        let _ = self.core.1.recv().await;
    }

    /// Wait until all of it is back, index chunks included.
    pub async fn all_back(&self) {
        let _ = self.index.1.recv().await;
    }

    fn set(&self, f: impl FnOnce(&mut View)) {
        let mut state = self.state.lock().unwrap();
        f(&mut state);
        if state.core == Phase::Ready {
            self.core.0.close();
        }
        if state.index == Phase::Ready {
            self.index.0.close();
        }
    }
}

fn statuses() -> &'static Mutex<std::collections::HashMap<AuthorId, Arc<Status>>> {
    static STATUSES: OnceLock<Mutex<std::collections::HashMap<AuthorId, Arc<Status>>>> =
        OnceLock::new();
    STATUSES.get_or_init(Default::default)
}

/// A fresh status for `author`'s doc, replacing any earlier one: called when an engine opens
/// the doc, since a doc opened again may be a new, empty one.
pub fn begin(author: AuthorId) -> Arc<Status> {
    let status = Arc::new(Status::default());
    statuses().lock().unwrap().insert(author, status.clone());
    status
}

/// Settle `author`'s restore as an identity with no snapshot to read, without reading one.
/// For a harness with no Sia account, so the loops held on the restore can run; nothing
/// in the app calls it, since over a real account it would release those loops to publish
/// a doc nobody put back.
pub fn settle_with_nothing_to_restore(author: &AuthorId) {
    status(author).set(|s| {
        s.core = Phase::Ready;
        s.index = Phase::Ready;
    });
}

/// The status for `author`'s doc, creating one when no engine began one.
pub fn status(author: &AuthorId) -> Arc<Status> {
    statuses()
        .lock()
        .unwrap()
        .entry(*author)
        .or_default()
        .clone()
}

thread_local! {
    /// The staging store a tab keeps the pointer cache in, by author. A desktop's doc is
    /// durable, so it almost never restores and keeps no cache.
    static POINTER_NOTES: std::cell::RefCell<std::collections::HashMap<AuthorId, Arc<crate::staging::Staging>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn pointer_note(author: &AuthorId) -> String {
    format!("snapshot-pointer-{}", author.fmt_short())
}

/// Keep the snapshot pointer for `author`'s doc in `staging`, so the next session can read
/// the snapshot without asking the DHT.
pub fn install_pointer_cache(author: AuthorId, staging: Arc<crate::staging::Staging>) {
    POINTER_NOTES.with(|n| n.borrow_mut().insert(author, staging));
}

fn pointer_store(author: &AuthorId) -> Option<Arc<crate::staging::Staging>> {
    POINTER_NOTES.with(|n| n.borrow().get(author).cloned())
}

/// Remember where the snapshot now is, where a cache is kept. Best-effort: a cache that
/// will not write costs the next session one DHT lookup.
pub(crate) async fn cache_pointer(author: &AuthorId, url: &str) {
    if let Some(staging) = pointer_store(author) {
        if let Err(e) = staging
            .write_note(&pointer_note(author), url.as_bytes())
            .await
        {
            log::warn!("curator restore: pointer not cached: {e}");
        }
    }
}

async fn cached_pointer(author: &AuthorId) -> Option<String> {
    let staging = pointer_store(author)?;
    let bytes = staging.read_note(&pointer_note(author)).await.ok()??;
    String::from_utf8(bytes).ok().filter(|u| !u.is_empty())
}

/// What a restore runs against.
pub struct RestoreContext<D> {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    pub app_key: [u8; 32],
    pub durable: D,
    /// Whether this doc outlives the process. A durable doc marked restored has nothing to
    /// put back; an in-memory one may have had the mark synced in from another instance
    /// within a second of opening, before anything of its own was put back.
    pub persistent: bool,
}

/// Put the doc back, retrying until it is — or until the snapshot reads as outdated —
/// reporting into `status`. `now` gives the time to stamp the restored mark with.
pub async fn run_restore<D: Durable>(
    ctx: RestoreContext<D>,
    status: Arc<Status>,
    now: impl Fn() -> String,
) {
    if ctx.persistent
        && matches!(
            crate::read_record(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::RESTORED_COLLECTION,
                SELF_RKEY,
            )
            .await,
            Ok(Some(_))
        )
    {
        status.set(|s| {
            s.core = Phase::Ready;
            s.index = Phase::Ready;
        });
        return;
    }
    let mut attempt = 0;
    loop {
        match restore_once(&ctx, &status, &now).await {
            Outcome::Restored { records } => {
                log::info!("curator restore: {records} record(s) put back");
                return;
            }
            Outcome::None => {
                log::info!("curator restore: no snapshot published");
                return;
            }
            Outcome::Outdated(error) => {
                log::warn!(
                    "curator restore: snapshot in a format this version does not read: {error}"
                );
                status.set(|s| {
                    s.core = Phase::Outdated;
                    s.last_error = Some(error);
                });
                return;
            }
            Outcome::Unknown { error, core } => {
                log::warn!(
                    "curator restore: snapshot not read (core {}), retrying: {error}",
                    if core { "back" } else { "not back" }
                );
                status.set(|s| {
                    if s.core != Phase::Ready {
                        s.core = Phase::Unknown;
                    }
                    s.index = Phase::Unknown;
                    s.last_error = Some(error);
                });
            }
        }
        n0_future::time::sleep(RETRY[attempt.min(RETRY.len() - 1)]).await;
        attempt += 1;
    }
}

/// One attempt: read the snapshot and put back what the doc lacks, marking the doc restored
/// once core is back.
pub async fn restore_once<D: Durable>(
    ctx: &RestoreContext<D>,
    status: &Status,
    now: &impl Fn() -> String,
) -> Outcome {
    let cached = cached_pointer(&ctx.author_id).await;
    let key = pin_derive::snapshot_key(&ctx.app_key);
    let (first, url) = match read_snapshot(&ctx.durable, &key, cached.as_deref()).await {
        Read::Got { first, url } => (first, url),
        Read::None => {
            return match mark_restored(ctx, now).await {
                Ok(()) => {
                    status.set(|s| {
                        s.core = Phase::Ready;
                        s.index = Phase::Ready;
                        s.last_error = None;
                    });
                    Outcome::None
                }
                Err(error) => Outcome::Unknown { error, core: false },
            };
        }
        Read::Unknown(error) => return Outcome::Unknown { error, core: false },
        Read::Outdated(error) => return Outcome::Outdated(error),
    };
    if let Some(url) = url {
        cache_pointer(&ctx.author_id, &url).await;
    }

    let held = match held_addresses(&ctx.doc).await {
        Ok(held) => held,
        Err(error) => return Outcome::Unknown { error, core: false },
    };
    let ledger = crate::withdrawn::ledger(&ctx.author_id);
    let withdrawn = match &ledger {
        Some(l) => l.addresses().await,
        None => Default::default(),
    };
    let mut in_snapshot = HashSet::new();
    let mut records = 0;

    // The first object holds all of core, which is what the loops that publish current
    // state wait for; the chunks hold only index, so those loops need not wait on them.
    if let Err(error) = put_back(
        ctx,
        &first.entries,
        &held,
        &withdrawn,
        &mut in_snapshot,
        &mut records,
    )
    .await
    {
        return Outcome::Unknown { error, core: false };
    }
    if let Err(error) = mark_restored(ctx, now).await {
        return Outcome::Unknown { error, core: false };
    }
    status.set(|s| s.core = Phase::Ready);

    for group in first.chunks.chunks(CHUNK_READS) {
        let read =
            n0_future::join_all(group.iter().map(|url| read_chunk(&ctx.durable, &key, url))).await;
        for chunk in read {
            let entries = match chunk {
                Ok(entries) => entries,
                // A restore that skipped one would report done over a doc missing that
                // slice of the index.
                Err(error) => return Outcome::Unknown { error, core: true },
            };
            if let Err(error) = put_back(
                ctx,
                &entries,
                &held,
                &withdrawn,
                &mut in_snapshot,
                &mut records,
            )
            .await
            {
                return Outcome::Unknown { error, core: true };
            }
        }
    }

    // A withdrawal the snapshot has caught up with has nothing left to protect against, and
    // this read is the one place that can say so — once all of it has been read.
    if let Some(ledger) = &ledger {
        ledger.forget_absent(&in_snapshot).await;
    }
    status.set(|s| {
        s.index = Phase::Ready;
        s.last_error = None;
    });
    Outcome::Restored { records }
}

async fn put_back<D>(
    ctx: &RestoreContext<D>,
    entries: &[Entry],
    held: &HashSet<String>,
    withdrawn: &std::collections::BTreeSet<String>,
    in_snapshot: &mut HashSet<String>,
    records: &mut usize,
) -> Result<(), String> {
    for e in entries {
        let address = crate::withdrawn::address(&e.c, &e.k);
        in_snapshot.insert(address.clone());
        if withdrawn.contains(&address) || held.contains(&address) {
            continue;
        }
        let value = pin_crypto::b64_decode(&e.v)
            .ok_or_else(|| format!("snapshot record {address}: not base64"))?;
        crate::write_record(&ctx.doc, ctx.author_id, &e.c, &e.k, value).await?;
        *records += 1;
    }
    Ok(())
}

/// Say the doc holds this identity's state: the record the Curator's settings read waits on.
async fn mark_restored<D>(
    ctx: &RestoreContext<D>,
    now: &impl Fn() -> String,
) -> Result<(), String> {
    let value = serde_json::to_vec(&serde_json::json!({ "at": now() }))
        .map_err(|e| format!("encode restored mark: {e}"))?;
    crate::write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::RESTORED_COLLECTION,
        SELF_RKEY,
        value,
    )
    .await
}

/// Every record address the doc holds now.
async fn held_addresses(doc: &Doc) -> Result<HashSet<String>, String> {
    let mut stream = Box::pin(
        doc.get_many(Query::all().build())
            .await
            .map_err(|e| format!("list doc: {e}"))?,
    );
    let mut held = HashSet::new();
    while let Some(entry) = stream.next().await {
        let entry = entry.map_err(|e| format!("list doc: {e}"))?;
        if let Some(key) = RecordKey::parse(&String::from_utf8_lossy(entry.key())) {
            held.insert(crate::withdrawn::address(&key.collection, &key.rkey));
        }
    }
    Ok(held)
}

/// The snapshot, by the ladder: the cached pointer, the locator, then the scope.
async fn read_snapshot(d: &impl Durable, key: &[u8; 32], cached: Option<&str>) -> Read {
    let via_pointers = read_via_pointers(d, key, cached).await;
    let unknown = match via_pointers {
        Read::Got { .. } | Read::None => return via_pointers,
        // An outdated object named by a pointer is still asked of the scope: a pointer can
        // be stale, and the scope's newest snapshot is the one that decides.
        Read::Unknown(e) | Read::Outdated(e) => e,
    };
    read_from_scope(d, key, unknown).await
}

/// The snapshot a cached pointer or the locator names. Never answers `None`: a locator
/// naming nothing is also what a relay rate-limiting us returns, so whether anything was
/// published is the scope's question.
async fn read_via_pointers(d: &impl Durable, key: &[u8; 32], cached: Option<&str>) -> Read {
    if let Some(url) = cached {
        if let read @ Read::Got { .. } = read_first(d.download_url(url).await, key, url, Some(url))
        {
            return read;
        }
    }
    // Nothing cached, or what was cached names an object superseded and reclaimed. Both
    // want the locator asked which snapshot is current.
    let current = match d.locator().await {
        Lookup::Found(records) => pin_pkarr::rejoin_txt(&records, SETTINGS_POINTER_PREFIX),
        Lookup::Absent => return Read::Unknown("settings locator: nothing published".into()),
        Lookup::Unknown(why) => return Read::Unknown(format!("settings locator: {why}")),
    };
    if current.is_empty() {
        return Read::Unknown("settings locator names no snapshot".into());
    }
    if Some(current.as_str()) == cached {
        return Read::Unknown(format!("snapshot {current}: unreadable"));
    }
    read_first(
        d.download_url(&current).await,
        key,
        &current,
        Some(&current),
    )
}

/// The newest snapshot this identity's scope holds, found by its tag and ordered by when
/// the indexer made it — a fingerprint says which doc an object holds, never which of two
/// is later, and restoring a superseded one would put stale records back.
async fn read_from_scope(d: &impl Durable, key: &[u8; 32], via_pointers: String) -> Read {
    let held = match d.list().await {
        Ok(held) => held,
        Err(e) => return Read::Unknown(format!("scope walk: {e}")),
    };
    let tagged: Vec<&pin_sia::PinnedObjectInfo> = held
        .iter()
        .filter(|o| pin_derive::is_snapshot_tag(&o.metadata))
        .collect();
    let newest = tagged
        .iter()
        .filter_map(|o| crate::iso_secs(&o.created_at).map(|at| (at, &o.created_at, *o)))
        .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    if let Some((_, _, object)) = newest {
        let read = d.download_id(&object.id).await;
        return read_first(read, key, &format!("object {}", object.id), None);
    }
    if !tagged.is_empty() {
        // The indexer stamps when, so this is not a state it produces — and taking one
        // anyway is the clobbering case, so it stays unknown for a later attempt.
        return Read::Unknown(format!(
            "{} snapshots in scope carry no readable createdAt",
            tagged.len()
        ));
    }
    // A listing that came back WITH objects has answered, so none of them being a snapshot
    // is a fact about the account.
    if !held.is_empty() {
        return Read::None;
    }
    // An empty listing is the one shape a hiccup can fake; the byte total is a separate
    // answer that says whether to believe it.
    if d.holds_nothing().await {
        Read::None
    } else {
        Read::Unknown(via_pointers)
    }
}

/// A downloaded first object, opened.
pub(crate) fn read_first(
    bytes: Result<Vec<u8>, String>,
    key: &[u8; 32],
    what: &str,
    url: Option<&str>,
) -> Read {
    let value = match bytes.and_then(|b| open(key, &b)) {
        Ok(value) => value,
        Err(e) => return Read::Unknown(format!("snapshot {what}: {e}")),
    };
    match serde_json::from_value::<First>(value) {
        Ok(first) => Read::Got {
            first,
            url: url.map(str::to_string),
        },
        // Decrypted, so it is ours; any other shape — the bare array snapshots were before
        // chunking, say — is one this version does not read.
        Err(e) => Read::Outdated(format!("snapshot {what}: not a snapshot first object: {e}")),
    }
}

/// One index chunk's records.
async fn read_chunk(d: &impl Durable, key: &[u8; 32], url: &str) -> Result<Vec<Entry>, String> {
    let value = open(key, &d.download_url(url).await?).map_err(|e| format!("chunk {url}: {e}"))?;
    serde_json::from_value(value).map_err(|e| format!("chunk {url}: not a chunk: {e}"))
}

/// Decrypt a snapshot object and parse its JSON.
fn open(key: &[u8; 32], bytes: &[u8]) -> Result<serde_json::Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not text: {e}"))?;
    let plain = pin_crypto::decrypt(key, text)?;
    serde_json::from_slice(&plain).map_err(|e| format!("not JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NOW: &str = "2026-12-02T10:00:00.000Z";

    /// Sia and the DHT as a restore sees them.
    #[derive(Default)]
    struct Fake {
        by_url: HashMap<String, Vec<u8>>,
        by_id: HashMap<String, Vec<u8>>,
        locator: Option<Lookup>,
        /// `None` is a walk that fails.
        listing: Option<Vec<(&'static str, &'static str, bool)>>,
        holds_nothing: bool,
        failing_urls: Mutex<HashSet<String>>,
        downloads: AtomicUsize,
    }

    impl Durable for Fake {
        async fn locator(&self) -> Lookup {
            self.locator
                .clone()
                .unwrap_or_else(|| Lookup::Unknown("nobody answered".into()))
        }
        async fn download_url(&self, url: &str) -> Result<Vec<u8>, String> {
            self.downloads.fetch_add(1, Ordering::SeqCst);
            if self.failing_urls.lock().unwrap().contains(url) {
                return Err(format!("{url}: unreachable"));
            }
            self.by_url
                .get(url)
                .cloned()
                .ok_or_else(|| format!("{url}: not held"))
        }
        async fn download_id(&self, id: &str) -> Result<Vec<u8>, String> {
            self.downloads.fetch_add(1, Ordering::SeqCst);
            self.by_id
                .get(id)
                .cloned()
                .ok_or_else(|| format!("{id}: not held"))
        }
        async fn list(&self) -> Result<Vec<pin_sia::PinnedObjectInfo>, String> {
            match &self.listing {
                Some(objects) => Ok(objects
                    .iter()
                    .map(|(id, at, tagged)| object(id, at, *tagged))
                    .collect()),
                None => Err("scope walk: unreachable".into()),
            }
        }
        async fn holds_nothing(&self) -> bool {
            self.holds_nothing
        }
    }

    fn entry(c: &str, k: &str, v: &str) -> serde_json::Value {
        serde_json::json!({ "c": c, "k": k, "v": pin_crypto::b64_encode(v.as_bytes()) })
    }

    fn seal(app_key: &[u8; 32], value: &serde_json::Value) -> Vec<u8> {
        let key = pin_derive::snapshot_key(app_key);
        pin_crypto::encrypt(&key, value.to_string().as_bytes())
            .unwrap()
            .into_bytes()
    }

    fn first(entries: Vec<serde_json::Value>, chunks: &[&str]) -> serde_json::Value {
        serde_json::json!({ "entries": entries, "chunks": chunks })
    }

    fn object(id: &str, at: &str, tagged: bool) -> pin_sia::PinnedObjectInfo {
        pin_sia::PinnedObjectInfo {
            id: id.into(),
            created_at: at.into(),
            metadata: if tagged {
                String::from_utf8(pin_derive::snapshot_tag("fp")).unwrap()
            } else {
                String::new()
            },
            slabs: Vec::new(),
        }
    }

    fn locator_naming(url: &str) -> Lookup {
        Lookup::Found(pin_pkarr::chunk_txt(SETTINGS_POINTER_PREFIX, url))
    }

    fn ctx(me: &Identity, durable: Fake, persistent: bool) -> RestoreContext<Fake> {
        RestoreContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            durable,
            persistent,
        }
    }

    async fn held(me: &Identity, c: &str, k: &str) -> Option<String> {
        crate::read_record(&me.doc, &me.blobs, me.author_id, c, k)
            .await
            .unwrap()
            .map(|v| String::from_utf8(v).unwrap())
    }

    async fn marked(me: &Identity) -> bool {
        held(me, pin_derive::RESTORED_COLLECTION, SELF_RKEY)
            .await
            .is_some()
    }

    fn now() -> String {
        NOW.into()
    }

    /// THE LOCATOR NAMES THE SNAPSHOT: core goes back, then the chunk, and the doc is marked.
    #[tokio::test]
    async fn the_locator_names_the_snapshot_and_it_is_put_back_core_then_chunks() {
        let world = World::new();
        let me = Identity::new(&world, 41).await;
        let mut fake = Fake {
            locator: Some(locator_naming("sia://first")),
            ..Default::default()
        };
        fake.by_url.insert(
            "sia://first".into(),
            seal(
                &me.app_key,
                &first(vec![entry("endorse", "a", "like")], &["sia://c1"]),
            ),
        );
        fake.by_url.insert(
            "sia://c1".into(),
            seal(
                &me.app_key,
                &serde_json::json!([entry("directory", "d", "dir")]),
            ),
        );
        let status = Status::default();
        let outcome = restore_once(&ctx(&me, fake, false), &status, &now).await;

        assert_eq!(outcome, Outcome::Restored { records: 2 });
        assert_eq!(held(&me, "endorse", "a").await.as_deref(), Some("like"));
        assert_eq!(held(&me, "directory", "d").await.as_deref(), Some("dir"));
        assert!(marked(&me).await);
        assert_eq!(status.view().core, Phase::Ready);
        assert_eq!(status.view().index, Phase::Ready);
    }

    /// A POINTER CACHED ON THIS DEVICE is read first, with no DHT lookup, and the pointer the
    /// locator gave is what gets cached.
    #[tokio::test]
    async fn a_cached_pointer_is_read_without_the_locator_and_the_locators_answer_is_cached() {
        let world = World::new();
        let me = Identity::new(&world, 42).await;
        let staging = Arc::new(crate::staging::Staging::memory());
        install_pointer_cache(me.author_id, staging.clone());
        let snapshot = seal(&me.app_key, &first(vec![entry("endorse", "a", "x")], &[]));

        // First session: nothing cached, the locator answers, and its pointer is kept.
        let mut fake = Fake {
            locator: Some(locator_naming("sia://first")),
            ..Default::default()
        };
        fake.by_url.insert("sia://first".into(), snapshot.clone());
        restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert_eq!(
            cached_pointer(&me.author_id).await.as_deref(),
            Some("sia://first")
        );

        // Next session on this device: a fresh doc, the DHT answers nobody, and the cache
        // still finds the snapshot.
        let next = Identity::new(&world, 42).await;
        install_pointer_cache(next.author_id, staging);
        let mut fake = Fake::default();
        fake.by_url.insert("sia://first".into(), snapshot);
        let outcome = restore_once(&ctx(&next, fake, false), &Status::default(), &now).await;
        assert_eq!(outcome, Outcome::Restored { records: 1 });
    }

    /// THE SCOPE is asked when the pointers cannot answer, and the NEWEST tagged object by
    /// when the indexer made it is the one read; untagged objects are ignored.
    #[tokio::test]
    async fn the_scope_gives_the_newest_tagged_snapshot_when_the_pointers_cannot() {
        let world = World::new();
        let me = Identity::new(&world, 43).await;
        let mut fake = Fake {
            listing: Some(vec![
                ("old", "2026-11-01T00:00:00.000Z", true),
                ("new", "2026-11-02T00:00:00.000Z", true),
                ("post", "2026-11-03T00:00:00.000Z", false),
            ]),
            ..Default::default()
        };
        fake.by_id.insert(
            "old".into(),
            seal(&me.app_key, &first(vec![entry("endorse", "a", "old")], &[])),
        );
        fake.by_id.insert(
            "new".into(),
            seal(&me.app_key, &first(vec![entry("endorse", "a", "new")], &[])),
        );
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert_eq!(outcome, Outcome::Restored { records: 1 });
        assert_eq!(held(&me, "endorse", "a").await.as_deref(), Some("new"));
    }

    /// A SCOPE HOLDING OBJECTS AND NO SNAPSHOT has answered: nothing was ever published, and
    /// the doc is as restored as it can be.
    #[tokio::test]
    async fn a_scope_with_objects_and_no_snapshot_is_none_and_marks_the_doc() {
        let world = World::new();
        let me = Identity::new(&world, 44).await;
        let fake = Fake {
            locator: Some(Lookup::Absent),
            listing: Some(vec![("post", "2026-11-03T00:00:00.000Z", false)]),
            ..Default::default()
        };
        let status = Status::default();
        assert_eq!(
            restore_once(&ctx(&me, fake, false), &status, &now).await,
            Outcome::None
        );
        assert!(marked(&me).await);
        assert_eq!(status.view().core, Phase::Ready);
        assert_eq!(status.view().index, Phase::Ready);
    }

    /// AN EMPTY LISTING is believed only when the byte total agrees; otherwise it is a
    /// hiccup, nothing is marked, and nothing is released.
    #[tokio::test]
    async fn an_empty_listing_is_none_only_when_the_account_holds_nothing() {
        let world = World::new();
        let me = Identity::new(&world, 45).await;
        let fake = Fake {
            listing: Some(Vec::new()),
            holds_nothing: false,
            ..Default::default()
        };
        let status = Status::default();
        let outcome = restore_once(&ctx(&me, fake, false), &status, &now).await;
        assert!(
            matches!(outcome, Outcome::Unknown { core: false, .. }),
            "{outcome:?}"
        );
        assert!(!marked(&me).await);
        assert_eq!(status.view().core, Phase::Pending);

        let fake = Fake {
            listing: Some(Vec::new()),
            holds_nothing: true,
            ..Default::default()
        };
        assert_eq!(
            restore_once(&ctx(&me, fake, false), &status, &now).await,
            Outcome::None
        );
        assert!(marked(&me).await);
    }

    /// ADDITIVE: a record the doc holds is left as it is, and one this device withdrew is not
    /// put back; a withdrawal the snapshot no longer holds is forgotten.
    #[tokio::test]
    async fn what_the_doc_holds_and_what_was_withdrawn_are_left_alone() {
        let world = World::new();
        let me = Identity::new(&world, 46).await;
        let staging = Arc::new(crate::staging::Staging::memory());
        crate::withdrawn::install(
            me.author_id,
            crate::withdrawn::Withdrawn::open(staging, &me.author_id).await,
        );
        let ledger = crate::withdrawn::ledger(&me.author_id).unwrap();
        ledger.remember("endorse/gone".into()).await.unwrap();
        ledger.remember("endorse/long-gone".into()).await.unwrap();
        crate::write_record(
            &me.doc,
            me.author_id,
            "endorse",
            "kept",
            b"current".to_vec(),
        )
        .await
        .unwrap();
        let mut fake = Fake {
            locator: Some(locator_naming("sia://first")),
            ..Default::default()
        };
        fake.by_url.insert(
            "sia://first".into(),
            seal(
                &me.app_key,
                &first(
                    vec![
                        entry("endorse", "kept", "stale"),
                        entry("endorse", "gone", "stale"),
                        entry("endorse", "new", "x"),
                    ],
                    &[],
                ),
            ),
        );
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;

        assert_eq!(outcome, Outcome::Restored { records: 1 });
        assert_eq!(
            held(&me, "endorse", "kept").await.as_deref(),
            Some("current")
        );
        assert_eq!(held(&me, "endorse", "gone").await, None);
        assert_eq!(
            ledger.addresses().await,
            std::collections::BTreeSet::from(["endorse/gone".to_string()]),
            "the snapshot still holds `gone`, and no longer `long-gone`"
        );
    }

    /// A CHUNK THAT WILL NOT READ leaves core back and the index not: the loops that wait on
    /// core run, the snapshot loop does not, and the next attempt finishes.
    #[tokio::test]
    async fn a_chunk_that_will_not_read_leaves_core_back_and_a_retry_finishes() {
        let world = World::new();
        let me = Identity::new(&world, 47).await;
        let mut fake = Fake {
            locator: Some(locator_naming("sia://first")),
            ..Default::default()
        };
        fake.by_url.insert(
            "sia://first".into(),
            seal(
                &me.app_key,
                &first(vec![entry("endorse", "a", "x")], &["sia://c1"]),
            ),
        );
        fake.by_url.insert(
            "sia://c1".into(),
            seal(
                &me.app_key,
                &serde_json::json!([entry("directory", "d", "dir")]),
            ),
        );
        fake.failing_urls.lock().unwrap().insert("sia://c1".into());
        let ctx = ctx(&me, fake, false);
        let status = Status::default();

        let outcome = restore_once(&ctx, &status, &now).await;
        assert!(
            matches!(outcome, Outcome::Unknown { core: true, .. }),
            "{outcome:?}"
        );
        assert!(marked(&me).await);
        assert_eq!(status.view().core, Phase::Ready);
        assert_eq!(status.view().index, Phase::Pending);
        assert_eq!(held(&me, "directory", "d").await, None);

        ctx.durable.failing_urls.lock().unwrap().clear();
        assert_eq!(
            restore_once(&ctx, &status, &now).await,
            Outcome::Restored { records: 1 }
        );
        assert_eq!(status.view().index, Phase::Ready);
    }

    /// A SNAPSHOT IN A SHAPE THIS VERSION DOES NOT WRITE is outdated, never empty, and the doc
    /// is not marked.
    #[tokio::test]
    async fn a_snapshot_of_another_shape_is_outdated() {
        let world = World::new();
        let me = Identity::new(&world, 49).await;
        let mut fake = Fake {
            listing: Some(vec![("snap", "2026-11-03T00:00:00.000Z", true)]),
            ..Default::default()
        };
        fake.by_id.insert(
            "snap".into(),
            seal(
                &me.app_key,
                &serde_json::json!([entry("endorse", "a", "x")]),
            ),
        );
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert!(matches!(outcome, Outcome::Outdated(_)), "{outcome:?}");
        assert!(!marked(&me).await);
    }

    /// A DURABLE DOC ALREADY MARKED restored is ready without reading anything.
    #[tokio::test]
    async fn a_marked_persistent_doc_reads_nothing() {
        let world = World::new();
        let me = Identity::new(&world, 50).await;
        crate::write_record(
            &me.doc,
            me.author_id,
            pin_derive::RESTORED_COLLECTION,
            SELF_RKEY,
            b"{}".to_vec(),
        )
        .await
        .unwrap();

        let status = Arc::new(Status::default());
        run_restore(ctx(&me, Fake::default(), true), status.clone(), now).await;
        assert_eq!(status.view().core, Phase::Ready);
        assert_eq!(status.view().index, Phase::Ready);
    }

    /// AN IN-MEMORY DOC MARKED restored is read anyway: the mark may have synced in from
    /// another instance before anything of its own was put back.
    #[tokio::test]
    async fn a_marked_in_memory_doc_is_read_anyway() {
        let world = World::new();
        let me = Identity::new(&world, 51).await;
        crate::write_record(
            &me.doc,
            me.author_id,
            pin_derive::RESTORED_COLLECTION,
            SELF_RKEY,
            b"{}".to_vec(),
        )
        .await
        .unwrap();
        let mut fake = Fake {
            locator: Some(locator_naming("sia://first")),
            ..Default::default()
        };
        fake.by_url.insert(
            "sia://first".into(),
            seal(&me.app_key, &first(vec![entry("endorse", "a", "x")], &[])),
        );
        let status = Arc::new(Status::default());
        run_restore(ctx(&me, fake, false), status.clone(), now).await;
        assert_eq!(held(&me, "endorse", "a").await.as_deref(), Some("x"));
    }

    /// THE LOOPS WAIT: a waiter on core returns once core is back, one on everything only
    /// once the index is too, and one that starts waiting after is not held.
    #[tokio::test]
    async fn waiters_return_when_their_part_is_back() {
        let status = Arc::new(Status::default());
        let core = {
            let s = status.clone();
            tokio::spawn(async move { s.core_back().await })
        };
        let all = {
            let s = status.clone();
            tokio::spawn(async move { s.all_back().await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!core.is_finished() && !all.is_finished());
        status.set(|s| s.core = Phase::Ready);
        core.await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!all.is_finished());
        status.set(|s| s.index = Phase::Ready);
        all.await.unwrap();
        status.core_back().await;
    }

    /// A CACHED POINTER NAMING A RECLAIMED OBJECT falls back to the locator, and the
    /// locator's answer replaces it in the cache.
    #[tokio::test]
    async fn a_cached_pointer_to_a_reclaimed_object_falls_back_to_the_locator() {
        let world = World::new();
        let me = Identity::new(&world, 52).await;
        let staging = Arc::new(crate::staging::Staging::memory());
        install_pointer_cache(me.author_id, staging);
        cache_pointer(&me.author_id, "sia://reclaimed").await;
        let mut fake = Fake {
            locator: Some(locator_naming("sia://current")),
            ..Default::default()
        };
        fake.by_url.insert(
            "sia://current".into(),
            seal(&me.app_key, &first(vec![entry("endorse", "a", "x")], &[])),
        );
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert_eq!(outcome, Outcome::Restored { records: 1 });
        assert_eq!(
            cached_pointer(&me.author_id).await.as_deref(),
            Some("sia://current")
        );
    }

    /// A SNAPSHOT THAT WILL NOT READ from any rung is unknown, and the cache keeps what it
    /// held: a pointer that answered nothing is never the one a later session starts from.
    #[tokio::test]
    async fn a_snapshot_no_rung_can_read_is_unknown_and_the_cache_is_left_alone() {
        let world = World::new();
        let me = Identity::new(&world, 53).await;
        install_pointer_cache(me.author_id, Arc::new(crate::staging::Staging::memory()));
        cache_pointer(&me.author_id, "sia://cached").await;
        let fake = Fake {
            locator: Some(locator_naming("sia://current")),
            listing: Some(vec![("snap", "2026-11-03T00:00:00.000Z", true)]),
            ..Default::default()
        };
        let status = Status::default();
        let outcome = restore_once(&ctx(&me, fake, false), &status, &now).await;
        assert!(
            matches!(outcome, Outcome::Unknown { core: false, .. }),
            "{outcome:?}"
        );
        assert!(!marked(&me).await);
        assert_eq!(
            cached_pointer(&me.author_id).await.as_deref(),
            Some("sia://cached")
        );
    }

    /// A LOCATOR THAT ANSWERS WITH NOTHING is not an identity that published nothing — a
    /// relay limiting us answers the same — so the scope is asked.
    #[tokio::test]
    async fn a_locator_answering_nothing_sends_the_read_to_the_scope() {
        let world = World::new();
        let me = Identity::new(&world, 54).await;
        let mut fake = Fake {
            locator: Some(Lookup::Found(Vec::new())),
            listing: Some(vec![("snap", "2026-11-03T00:00:00.000Z", true)]),
            ..Default::default()
        };
        fake.by_id.insert(
            "snap".into(),
            seal(&me.app_key, &first(vec![entry("endorse", "a", "x")], &[])),
        );
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert_eq!(outcome, Outcome::Restored { records: 1 });
    }

    /// SNAPSHOTS NOTHING PLACES IN TIME are not guessed between: taking one could put a
    /// superseded doc back.
    #[tokio::test]
    async fn snapshots_with_no_readable_time_are_unknown() {
        let world = World::new();
        let me = Identity::new(&world, 55).await;
        let mut fake = Fake {
            listing: Some(vec![("a", "", true), ("b", "not a time", true)]),
            ..Default::default()
        };
        // Both readable, so a guess between them would restore one.
        for id in ["a", "b"] {
            fake.by_id.insert(
                id.into(),
                seal(&me.app_key, &first(vec![entry("endorse", id, "x")], &[])),
            );
        }
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert!(
            matches!(outcome, Outcome::Unknown { core: false, .. }),
            "{outcome:?}"
        );
        assert!(!marked(&me).await);
    }

    /// A SCOPE THAT WILL NOT ENUMERATE settles nothing.
    #[tokio::test]
    async fn a_scope_that_will_not_list_is_unknown() {
        let world = World::new();
        let me = Identity::new(&world, 56).await;
        let fake = Fake {
            locator: Some(Lookup::Absent),
            listing: None,
            holds_nothing: true,
            ..Default::default()
        };
        let outcome = restore_once(&ctx(&me, fake, false), &Status::default(), &now).await;
        assert!(
            matches!(outcome, Outcome::Unknown { core: false, .. }),
            "{outcome:?}"
        );
        assert!(!marked(&me).await);
    }
}
