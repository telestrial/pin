//! Pin's Sia layer: connect, byte I/O, and the pinned-objects walk.
//!
//! See Cargo.toml for why this is one crate rather than two implementations. The
//! short version: `sia_storage` already handles the per-target transport, so nothing
//! here branches on target; what this removes is a hand-maintained duplication
//! between the TypeScript client and the desktop backend, and it gives the connect
//! typestate a home outside React.
//!
//! Everything is coarse and handle-free — plain data in, plain data out. A live
//! `Object` never leaves a method, because the desktop's copy of this surface has to
//! survive an IPC hop where handles cannot travel. That constraint is what let the
//! metering / repack / reset / slab-inspector sites collapse onto plain descriptors.

use std::io::Cursor;
use std::sync::Arc;

use sia_storage::{
    app_id, AppKey, AppMetadata, ApprovedState, Builder, DateTime, DownloadOptions, Hash256,
    Object, ObjectEvent, ObjectsCursor, PackedUploadOptions, RequestingApprovalState, Sdk, Slab,
    UploadOptions, Utc,
};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::Mutex;

/// A reader that counts and content-hashes what passes through it, so an upload fed
/// from a stream still knows the size and plaintext fingerprint of what it sent.
struct Hashing<R> {
    inner: R,
    hasher: pin_crypto::ContentHasher,
    len: u64,
}

impl<R> Hashing<R> {
    fn new(inner: R) -> Self {
        Hashing {
            inner,
            hasher: pin_crypto::ContentHasher::default(),
            len: 0,
        }
    }

    fn finish(self) -> (u64, String) {
        (self.len, self.hasher.finish())
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Hashing<R> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let this = &mut *self;
        let polled = std::pin::Pin::new(&mut this.inner).poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = polled {
            let read = &buf.filled()[before..];
            this.hasher.update(read);
            this.len += read.len() as u64;
        }
        polled
    }
}

/// Recovery-phrase helpers, re-exported so callers need not depend on `sia_storage`
/// directly. These are pure — no session, no network.
pub use sia_storage::{generate_recovery_phrase, validate_recovery_phrase};

/// The public key for an AppKey, rendered the way Sia renders it (`ed25519:<hex>`).
///
/// Pure, so a caller can have it before connecting — which matters because the app
/// stamps it into every channel manifest it publishes as `authorPubkey`, and the
/// accessor that reads it is synchronous.
pub fn public_key(app_key: &[u8; 32]) -> String {
    AppKey::import(*app_key).public_key().to_string()
}

/// Must match the frontend's `APP_META` (src/lib.rs constants) exactly. The AppID
/// derives the object-encryption scope, so a mismatch silently reads and writes a
/// DIFFERENT scope rather than failing — which is why it is pinned here as the one
/// definition both targets compile against.
fn app_meta() -> AppMetadata {
    AppMetadata {
        id: app_id!("f6b7539e181e45ee750a491a58aa8392830a17c402115cf47c6e7dfe9f7ffcb0"),
        name: "Pin",
        description: "A Sia storage app",
        service_url: "https://sia.storage",
        logo_url: None,
        callback_url: None,
    }
}

/// Year-9999, which makes an item's share URL effectively permanent. Verified as
/// accepted by the indexer in the project's day-0 probe, and mirrored from the
/// TypeScript `FAR_FUTURE`.
fn far_future() -> DateTime<Utc> {
    "9999-12-31T00:00:00Z".parse().expect("valid timestamp")
}

/// Fired once per uploaded shard, so a caller can drive a progress bar.
///
/// Nullary on purpose: the app only ever counts shards, and keeping the SDK's
/// `ShardProgress` out of the signature means neither binding layer has to depend on
/// `sia_storage` just to pass a callback through. The `Send + Sync` bound is present
/// natively and absent on wasm, matching what the SDK itself requires per target.
#[cfg(not(target_arch = "wasm32"))]
pub type ShardCallback = Arc<dyn Fn() + Send + Sync + 'static>;
#[cfg(target_arch = "wasm32")]
pub type ShardCallback = Arc<dyn Fn() + 'static>;

fn upload_options(on_shard: Option<ShardCallback>) -> UploadOptions {
    match on_shard {
        Some(cb) => UploadOptions::default().on_shard_uploaded(move |_| cb()),
        None => UploadOptions::default(),
    }
}

/// How many shards a packed upload of `total_bytes` sends, so a count of shard callbacks
/// can be shown as a fraction. Read from the SDK's own defaults, which are what every
/// upload here uses. An estimate: packing can share a slab with nothing else in the upload,
/// and a shard is reported again when its slab has to be uploaded again.
pub fn packed_upload_shards(total_bytes: u64) -> u64 {
    let options = PackedUploadOptions::default();
    let per_slab = options.optimal_data_size() as u64;
    let slabs = total_bytes.div_ceil(per_slab).max(1);
    slabs * (u64::from(options.data_shards) + u64::from(options.parity_shards))
}

/// The packed upload's own options type, which carries the callback as a field rather
/// than through a builder — so the two cannot share one constructor even though they
/// mean the same thing to a caller.
fn packed_upload_options(on_shard: Option<ShardCallback>) -> PackedUploadOptions {
    let mut options = PackedUploadOptions::default();
    if let Some(cb) = on_shard {
        options.shard_uploaded = Some(Arc::new(move |_| cb()));
    }
    options
}

/// Run an SDK future somewhere it is allowed to spawn.
///
/// `sia_storage` spawns background work — the periodic host refresh, connection
/// pre-warming — and on wasm it does so with `tokio::task::spawn_local`, which
/// PANICS outside a `LocalSet`. A panic inside a future driven by
/// `wasm_bindgen_futures` doesn't reject the JS promise, it leaves it pending
/// forever, so the symptom is a hang rather than an error. Every call that can reach
/// `Sdk::new` or an upload has to go through here.
///
/// Natively there is a real runtime with a real `spawn`, so this is just the future.
#[cfg(target_arch = "wasm32")]
async fn drive<F: std::future::Future>(fut: F) -> F::Output {
    // Scoped to the call: work spawned inside stops when it returns. That costs the
    // 10-minute host-refresh loop its continuity — hosts are still fetched up front
    // by `Sdk::new`, so a session starts correct and only goes stale — and it costs
    // connection pre-warming, which is an optimization. Both are worth more than a
    // hang, and a longer-lived home for them wants a driver this layer doesn't have.
    tokio::task::LocalSet::new().run_until(fut).await
}

#[cfg(not(target_arch = "wasm32"))]
async fn drive<F: std::future::Future>(fut: F) -> F::Output {
    fut.await
}

// --- plain descriptors --------------------------------------------------------
//
// serde `camelCase` so these deserialize straight into the shapes the frontend
// already reads, whether they arrive over wasm-bindgen or over Tauri IPC.

/// One uploaded object.
///
/// `content_hash` is a CIDv1 of the PLAINTEXT (see `pin_crypto::content_hash`), which
/// is not really a Sia concept — but this is the one place that holds the plaintext,
/// and stamping it here is what lets both hops report it from a single implementation.
/// It used to be added by each caller instead, and the two callers promptly diverged:
/// the desktop client hashed the bytes in TypeScript while the browser client did not,
/// so the same bytes carried a cache key on one platform and none on the other.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Uploaded {
    pub id: String,
    /// Named explicitly because `camelCase` would emit `itemUrl`, and the frontend
    /// spells acronyms in full (`itemURL`). Serde's rename_all only knows word
    /// boundaries, not which words are acronyms, so any field ending in one has to say
    /// so — the alternative is each caller re-mapping the name, which is how the
    /// browser came to read `itemURL` off a payload that carried `itemUrl`.
    #[serde(rename = "itemURL")]
    pub item_url: String,
    pub byte_size: u64,
    pub content_hash: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSnapshot {
    pub pinned_data: u64,
    pub pinned_size: u64,
    /// Actual content bytes across every pinned object in this AppKey's scope,
    /// summed from slab lengths. This is what the storage meter shows, because
    /// `pinned_data` counts whole 40 MiB slab allocations and so overstates what the
    /// user would recognise as "what I am storing".
    pub raw_content_bytes: u64,
    pub max_pinned_data: u64,
    pub remaining_storage: u64,
    pub fetched_at: String,
}

/// A slab's identity as a string, for grouping objects by the slab they share.
///
/// The encryption key IS the slab's identity here — two objects reporting the same one
/// sit in the same slab, which is the only question repack asks of it. Hex rather than
/// the SDK's serde form so it needs no serializer and can't change shape underneath a
/// grouping that only ever compares it to itself.
pub fn slab_key_string(slab: &Slab) -> String {
    slab.encryption_key
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether an object call's error is the indexer saying the object is not in this account.
///
/// Read from text because the SDK flattens the indexer's typed status into a string for
/// every object call (`Error::App(format!("{e:?}"))`, through 0.13.5 and upstream master as
/// of 2026-10-22), so `Api(404, "object not found\n")` arrives as its debug form. The
/// indexer answers 404 with that body only when no object with the key exists in the
/// caller's account; an unknown route says `404 page not found`, anything else is a 500.
/// If the wording ever changes this reads false and a missing object is a failure again,
/// never the reverse. The SDK sorts indexer errors by body text itself
/// (`ERROR_OBJECT_UNPINNED_SLAB` in `app_client/http.rs`).
///
/// A possible fix upstream: map the object calls through `Error::from`, which yields the
/// typed `Error::AppClient(AppApiError::Api(StatusCode, _))` the SDK documents for telling
/// cases apart, and match `StatusCode::NOT_FOUND` here instead.
pub fn is_object_not_found(sdk_message: &str) -> bool {
    sdk_message.starts_with("Api(404, \"object not found")
}

/// How `download_item` begins an error for a share URL whose object the indexer does not
/// hold — classified while the SDK's variant is still in hand, since the formatted message
/// wraps the status where `is_object_not_found` cannot see it.
pub const OBJECT_NOT_HELD: &str = "object not held";

/// Whether a `download_item` error is `OBJECT_NOT_HELD`.
pub fn is_object_not_held(error: &str) -> bool {
    error.starts_with(OBJECT_NOT_HELD)
}

fn share_read_error(e: sia_storage::Error) -> String {
    match e {
        sia_storage::Error::App(m) if is_object_not_found(&m) => {
            format!("{OBJECT_NOT_HELD}: object_from_share_url: {m}")
        }
        e => format!("object_from_share_url: {e}"),
    }
}

/// What `Session::reclaim` did.
#[derive(Debug)]
pub struct Reclaimed {
    /// How many of the objects were deleted.
    pub deleted: usize,
    /// Each object whose delete failed, with why.
    pub failed: Vec<(String, String)>,
    /// The prune's result; `Ok` with no prune run when nothing was deleted.
    pub pruned: Result<(), String>,
}

/// A pinned object reduced to the plain data its consumers actually read.
///
/// `slabs` reuses the SDK's own `Slab`, whose serde already produces byte-for-byte
/// the TypeScript `Slab` interface, so repack and the slab inspector read it
/// unchanged.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedObjectInfo {
    pub id: String,
    /// ISO 8601. Stamped by the INDEXER rather than by us, which is what makes it safe
    /// to order two objects by: no clock of ours can skew it, and a metadata write
    /// leaves it alone (`updated_at` moves instead).
    pub created_at: String,
    /// The object's application-defined metadata, as the string it was written as.
    ///
    /// Owner-private and authenticated — sealed under a per-object key that is itself
    /// sealed to the AppKey, and separately signed — so this is something the identity
    /// said about its own object rather than anything a reader could plant. It does not
    /// cross a share, so an object can say what it is without telling whoever holds a
    /// link to it.
    ///
    /// A String and not bytes, because the only writer in this scope is Pin and Pin
    /// writes JSON. An object nobody tagged arrives as `""`, which is indistinguishable
    /// from a tag that will not parse — and both mean the same thing to every reader
    /// here, so the distinction would be one nothing could act on.
    pub metadata: String,
    pub slabs: Vec<Slab>,
}

/// An object's metadata as the string a reader parses.
///
/// Lossy on purpose. Metadata is arbitrary bytes to the SDK, and a reader here asks one
/// question of it — is this one of ours, and what does it say. Bytes that are not UTF-8
/// were not written by us, and replacement characters answer that as plainly as an error
/// would while sparing every caller a failure case that means the same thing as a tag it
/// cannot parse.
fn metadata_string(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

// --- the pinned-objects walk --------------------------------------------------

const EVENTS_PAGE_LIMIT: usize = 200;
/// How far the walk pages before refusing to answer.
///
/// 200 x 50 = 10,000 EVENTS, which is not 10,000 objects. The indexer keeps a tombstone
/// for every delete, so the log grows with everything the account has ever done and
/// never shrinks — measured 2026-09-26 on accounts in daily use since May: 710 events
/// behind 175 live objects, 535 of them deletes. A full account reset makes it LONGER,
/// a reset being deletes.
///
/// So this is a budget on history rather than on holdings, and raising it should be done
/// against a measurement: every page is a round trip, and 50 of them already is one.
const EVENTS_MAX_PAGES: usize = 50;

/// One current (non-deleted) object, owned so it outlives the event that carried it.
struct CurrentObject {
    id: String,
    created_at: DateTime<Utc>,
    metadata: Vec<u8>,
    slabs: Vec<Slab>,
}

/// Page through `object_events`, keep the latest event per id, drop the deleted ones.
///
/// This is the single home for the walk that the storage meter, the repack scope, the
/// full-reset enumeration and the slab inspector all need. It is a walk rather than a
/// listing because the indexer exposes the scope as an event log; "what do I currently
/// have" is a fold over it.
///
/// A COMPLETE fold or an error, never a partial one. The log is append-only — a delete
/// leaves a tombstone — and the cursor only pages forward from the oldest event, so
/// knowing the current state means reading all of it. A budget cut short used to return
/// what it had, which every consumer read as the whole scope: the meter undercounted and
/// repack saw a smaller scope, quietly. The snapshot rung then made it worse by reading
/// "no tagged object" as "this identity has published no snapshot", which is
/// deny-by-absence over a partial read.
///
/// It carries each object's METADATA out, already decrypted: `object_events` opens the
/// sealed object with the AppKey on the way past, so asking what an object is costs
/// nothing beyond this walk — no downloads, no trial decryption. That was being read
/// and thrown away here, and it is what lets a device with no pointer find its own
/// snapshot.
async fn walk_current(sdk: &Sdk) -> Result<Vec<CurrentObject>, String> {
    use std::collections::HashMap;

    let mut latest: HashMap<String, ObjectEvent> = HashMap::new();
    let mut cursor: Option<ObjectsCursor> = None;
    // Whether the log ran out, as opposed to the budget running out. Set on the two exits
    // that mean "that was the end"; an exhausted budget leaves it false and errors below.
    let mut reached_the_end = false;

    for _ in 0..EVENTS_MAX_PAGES {
        let events = sdk
            .object_events(cursor.take(), Some(EVENTS_PAGE_LIMIT))
            .await
            .map_err(|e| format!("object_events: {e}"))?;
        let n = events.len();
        if n == 0 {
            reached_the_end = true;
            break;
        }
        let last_after = events[n - 1].updated_at;
        let last_id = events[n - 1].id.clone();
        for ev in events {
            let key = ev.id.to_string();
            match latest.get(&key) {
                Some(prev) if prev.updated_at >= ev.updated_at => {}
                _ => {
                    latest.insert(key, ev);
                }
            }
        }
        // A short page is the last page.
        if n < EVENTS_PAGE_LIMIT {
            reached_the_end = true;
            break;
        }
        cursor = Some(ObjectsCursor {
            after: last_after,
            id: last_id,
        });
    }

    if !reached_the_end {
        return Err(format!(
            "object_events: this scope's log exceeds {} events, so the walk was cut short",
            EVENTS_MAX_PAGES * EVENTS_PAGE_LIMIT
        ));
    }

    let mut out = Vec::new();
    for ev in latest.into_values() {
        if ev.deleted {
            continue;
        }
        if let Some(obj) = ev.object {
            out.push(CurrentObject {
                id: ev.id.to_string(),
                created_at: obj.created_at,
                // Borrowed before `metadata` is moved out of the same object.
                slabs: obj.slabs().to_vec(),
                metadata: obj.metadata,
            });
        }
    }
    Ok(out)
}

/// Drain a download to bytes.
///
/// Uses `read_chunk` rather than an `AsyncRead` adapter, which keeps this free of a
/// tokio io dependency and so identical on both targets. This is also the path that
/// fails outright under the browser SDK inside WebView2 ("readable byte streams not
/// supported") — running it here is what fixes that.
///
/// Shared by the two ways to name an object: a share URL somebody published, and an id
/// in this identity's own scope. They differ only in how the handle is obtained.
async fn read_object(sdk: &Sdk, obj: &Object) -> Result<Vec<u8>, String> {
    let mut download = sdk
        .download(obj, DownloadOptions::default())
        .map_err(|e| format!("download start: {e}"))?;
    let mut out = Vec::new();
    loop {
        let chunk = download
            .read_chunk()
            .await
            .map_err(|e| format!("download read: {e}"))?;
        if chunk.is_empty() {
            break;
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

// --- session ------------------------------------------------------------------

/// The connect flow's in-progress builder.
///
/// `Builder` is a typestate: `request_connection`, `wait_for_approval` and `register`
/// each CONSUME `self` and return the next state. So a transition cannot borrow the
/// slot — it has to take the value out, consume it, and put the successor back. That
/// is also why a failed transition leaves the slot empty: the builder was moved into
/// the call and is gone. Restarting from `request_connection` is the only recovery,
/// which is a real behavioural difference from the JS SDK's builder.
enum Pending {
    AwaitingApproval(Builder<RequestingApprovalState>),
    Approved(Builder<ApprovedState>),
}

/// Holds the connect flow's progress and, once registered or restored, the `Sdk`.
///
/// Both binding layers own exactly one of these. Deliberately runtime-agnostic: every
/// method is a plain `async fn`, so the caller decides how it is driven — the desktop
/// dispatches onto a dedicated multi-thread runtime with the full driver set, while
/// the browser awaits on the event loop.
pub struct Session {
    pending: Mutex<Option<Pending>>,
    sdk: Mutex<Option<Arc<Sdk>>>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Session {
            pending: Mutex::new(None),
            sdk: Mutex::new(None),
        }
    }

    /// The connected `Sdk`, or an error naming the reason rather than panicking —
    /// every I/O op below funnels through here.
    ///
    /// Clones the `Arc` and releases the lock immediately, so no guard is ever held
    /// across the network await that follows.
    async fn sdk(&self) -> Result<Arc<Sdk>, String> {
        self.sdk
            .lock()
            .await
            .clone()
            .ok_or_else(|| "Sia is not connected".to_string())
    }

    pub async fn is_connected(&self) -> bool {
        self.sdk.lock().await.is_some()
    }

    /// Hex of the connected AppKey — what the app persists to restore this session,
    /// and what it hands to the other derivations as the one root secret.
    pub async fn app_key_hex(&self) -> Option<String> {
        let sdk = self.sdk.lock().await.clone()?;
        Some(pin_derive::encode_hex32(&sdk.app_key().export()))
    }

    // -- connect flow ----------------------------------------------------------

    /// Restore a session from a previously stored AppKey.
    ///
    /// `Ok(false)` means the indexer does not recognise the key — a normal outcome
    /// (approval was revoked, or the account was never registered), distinct from
    /// `Err`, which means the attempt itself failed. The caller sends the user back
    /// to the welcome screen either way, but only one of the two is worth reporting.
    pub async fn connect(&self, app_key_hex: &str, indexer_url: &str) -> Result<bool, String> {
        let bytes = pin_derive::decode_hex32(app_key_hex)
            .ok_or("app key must be 32-byte hex (64 chars)")?;
        let app_key = AppKey::import(bytes);
        let builder = Builder::new(indexer_url, app_meta()).map_err(|e| format!("builder: {e}"))?;
        match drive(builder.connected(&app_key))
            .await
            .map_err(|e| format!("connect: {e}"))?
        {
            Some(sdk) => {
                *self.sdk.lock().await = Some(Arc::new(sdk));
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Begin a new connection and return the URL the user must approve at.
    ///
    /// Overwrites any connect flow already in progress, so re-entering the welcome
    /// screen starts cleanly rather than inheriting a stale, possibly expired request.
    pub async fn request_connection(&self, indexer_url: &str) -> Result<String, String> {
        let builder = Builder::new(indexer_url, app_meta()).map_err(|e| format!("builder: {e}"))?;
        let builder = drive(builder.request_connection())
            .await
            .map_err(|e| format!("request connection: {e}"))?;
        let url = builder.response_url().to_string();
        *self.pending.lock().await = Some(Pending::AwaitingApproval(builder));
        Ok(url)
    }

    /// Block until the user approves at the indexer.
    ///
    /// This polls internally until approval or expiry, so it is one long call rather
    /// than something to re-drive from a timer. Already-approved is a no-op, which
    /// makes it safe against a double-invoke (React strict mode mounts effects twice).
    pub async fn wait_for_approval(&self) -> Result<(), String> {
        let pending = self.pending.lock().await.take();
        match pending {
            Some(Pending::AwaitingApproval(builder)) => {
                let approved = drive(builder.wait_for_approval())
                    .await
                    .map_err(|e| format!("approval: {e}"))?;
                *self.pending.lock().await = Some(Pending::Approved(approved));
                Ok(())
            }
            // Idempotent: put it back untouched.
            Some(already @ Pending::Approved(_)) => {
                *self.pending.lock().await = Some(already);
                Ok(())
            }
            None => Err("no connection request in progress".to_string()),
        }
    }

    /// Whether the Sia account the user just approved with already has a Pin account.
    ///
    /// Read off the approved connection without consuming it, so registration can
    /// still follow. Says nothing about which phrase that account was made with: see
    /// [`Session::matches_existing_app_key`].
    pub async fn reconnecting(&self) -> Result<bool, String> {
        match &*self.pending.lock().await {
            Some(Pending::Approved(builder)) => Ok(builder.reconnecting()),
            _ => Err("no approved connection".to_string()),
        }
    }

    /// Whether `mnemonic` is the phrase of a Pin account this Sia account already has.
    ///
    /// Registering a phrase that is not one of them makes a new, empty identity, so the
    /// recovery screen asks this first. Neither registers nor consumes the approved
    /// connection. Validated locally first, like `register`.
    pub async fn matches_existing_app_key(&self, mnemonic: &str) -> Result<bool, String> {
        validate_recovery_phrase(mnemonic).map_err(|e| format!("recovery phrase: {e}"))?;
        // Held across the check, which is what the tokio Mutex is for: a second screen
        // action cannot take the builder out from under it.
        let pending = self.pending.lock().await;
        match &*pending {
            Some(Pending::Approved(builder)) => drive(builder.matches_existing_app_key(mnemonic))
                .await
                .map_err(|e| format!("check phrase: {e}")),
            _ => Err("no approved connection".to_string()),
        }
    }

    /// Finish registration with the user's recovery phrase and hold the resulting
    /// `Sdk`. Returns the AppKey hex for the caller to persist.
    ///
    /// The phrase is validated first so an obvious typo fails locally, before the
    /// approved builder is consumed and made unrecoverable.
    pub async fn register(&self, mnemonic: &str) -> Result<String, String> {
        validate_recovery_phrase(mnemonic).map_err(|e| format!("recovery phrase: {e}"))?;

        let pending = self.pending.lock().await.take();
        let builder = match pending {
            Some(Pending::Approved(builder)) => builder,
            Some(waiting @ Pending::AwaitingApproval(_)) => {
                *self.pending.lock().await = Some(waiting);
                return Err("connection has not been approved yet".to_string());
            }
            None => return Err("no approved connection to register".to_string()),
        };

        let sdk = drive(builder.register(mnemonic))
            .await
            .map_err(|e| format!("register: {e}"))?;
        let key_hex = pin_derive::encode_hex32(&sdk.app_key().export());
        *self.sdk.lock().await = Some(Arc::new(sdk));
        Ok(key_hex)
    }

    // -- byte I/O --------------------------------------------------------------

    /// Upload bytes and take custody of them.
    ///
    /// `metadata` is application-defined bytes the object carries, readable from the
    /// scope walk without downloading anything — so it is how an object says what it
    /// is to a device that holds no record naming it. It does not cross a share and is
    /// not part of the object's identity, which is computed from the slabs alone.
    /// Callers with nothing to say pass `None`, which is what every caller but the
    /// snapshot does.
    pub async fn upload_item(
        &self,
        bytes: Vec<u8>,
        metadata: Option<Vec<u8>>,
        on_shard: Option<ShardCallback>,
    ) -> Result<Uploaded, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let byte_size = bytes.len() as u64;
            // Before the bytes are moved into the upload cursor.
            let content_hash = pin_crypto::content_hash(&bytes);
            let obj = sdk
                .upload(
                    Object::new(metadata),
                    Cursor::new(bytes),
                    upload_options(on_shard),
                )
                .await
                .map_err(|e| format!("upload: {e}"))?;
            sdk.pin_object(&obj)
                .await
                .map_err(|e| format!("pin: {e}"))?;
            Ok(Uploaded {
                id: obj.id().to_string(),
                item_url: sdk
                    .object_share_url(&obj, far_future())
                    .map_err(|e| format!("share: {e}"))?
                    .to_string(),
                byte_size,
                content_hash,
            })
        })
        .await
    }

    /// Bin-pack several objects into shared slabs.
    ///
    /// Each input still gets its own object and share URL, so callers can address them
    /// independently; they merely share slab capacity. That matters because a slab is
    /// allocated whole, so a post plus three small attachments would otherwise burn
    /// four of them. Results come back in input order.
    pub async fn upload_items_packed(
        &self,
        items: Vec<Vec<u8>>,
        on_shard: Option<ShardCallback>,
    ) -> Result<Vec<Uploaded>, String> {
        self.upload_readers_packed(items.into_iter().map(Cursor::new).collect(), on_shard)
            .await
    }

    /// `upload_items_packed` over readers, so no input has to sit in memory whole: a
    /// staged file is read from disk as the upload takes it. Each object's size and
    /// content hash are taken from the bytes as they pass, so they describe exactly
    /// what was uploaded.
    pub async fn upload_readers_packed<R: AsyncRead + Unpin>(
        &self,
        readers: Vec<R>,
        on_shard: Option<ShardCallback>,
    ) -> Result<Vec<Uploaded>, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let mut packed = sdk
                .upload_packed(packed_upload_options(on_shard))
                .map_err(|e| format!("packed upload: {e}"))?;
            // Indexed by input position — `finalize` preserves input order.
            let mut seen = Vec::with_capacity(readers.len());
            for reader in readers {
                let mut hashing = Hashing::new(reader);
                packed
                    .add(&mut hashing)
                    .await
                    .map_err(|e| format!("packed add: {e}"))?;
                seen.push(hashing.finish());
            }
            let objects = packed
                .finalize()
                .await
                .map_err(|e| format!("packed finalize: {e}"))?;

            let mut out = Vec::with_capacity(objects.len());
            for (obj, (byte_size, content_hash)) in objects.iter().zip(seen) {
                sdk.pin_object(obj).await.map_err(|e| format!("pin: {e}"))?;
                out.push(Uploaded {
                    id: obj.id().to_string(),
                    item_url: sdk
                        .object_share_url(obj, far_future())
                        .map_err(|e| format!("share: {e}"))?
                        .to_string(),
                    byte_size,
                    content_hash,
                });
            }
            Ok(out)
        })
        .await
    }

    /// Read a share URL's bytes in full. See `read_object` for the drain.
    pub async fn download_item(&self, url: &str) -> Result<Vec<u8>, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let obj = sdk
                .object_from_share_url(url)
                .await
                .map_err(share_read_error)?;
            read_object(&sdk, &obj).await
        })
        .await
    }

    /// Read an object's bytes by id, for an object this identity holds.
    ///
    /// `download_item` needs a pointer somebody published; this needs only the scope.
    /// That is the difference that matters for recovery: every mutable pointer Pin
    /// publishes ages off the DHT in about two hours, while the object it named is
    /// still sitting in the scope of whoever uploaded it.
    ///
    /// ERRORS rather than answering when the object cannot be fetched, and that is the
    /// load-bearing half. `get_object_slabs` returns `None` for a reclaimed object and
    /// for an unreachable indexer alike; nothing here may learn "there is nothing to
    /// read" from a read that failed.
    pub async fn download_object_by_id(&self, id: &str) -> Result<Vec<u8>, String> {
        let hash: Hash256 = id.parse().map_err(|e| format!("bad object id: {e:?}"))?;
        let sdk = self.sdk().await?;
        drive(async move {
            let obj = sdk
                .object(&hash)
                .await
                .map_err(|e| format!("object {hash}: {e}"))?;
            read_object(&sdk, &obj).await
        })
        .await
    }

    // -- custody ---------------------------------------------------------------

    /// Mirror a share URL's bytes into this scope, returning the object id.
    pub async fn pin_from_share_url(&self, url: &str) -> Result<String, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let obj = sdk
                .object_from_share_url(url)
                .await
                .map_err(share_read_error)?;
            sdk.pin_object(&obj)
                .await
                .map_err(|e| format!("pin: {e}"))?;
            Ok(obj.id().to_string())
        })
        .await
    }

    /// Resolve a share URL to its object id without taking custody.
    pub async fn resolve_object_id(&self, url: &str) -> Result<String, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let obj = sdk
                .object_from_share_url(url)
                .await
                .map_err(share_read_error)?;
            Ok(obj.id().to_string())
        })
        .await
    }

    /// Delete an object from this account. An object already gone counts as deleted, so a
    /// retry, or a second device reclaiming the same object, converges.
    pub async fn delete_object(&self, id: &str) -> Result<(), String> {
        let hash: Hash256 = id.parse().map_err(|e| format!("bad object id: {e:?}"))?;
        let sdk = self.sdk().await?;
        drive(async move {
            match sdk.delete_object(&hash).await {
                Ok(()) => Ok(()),
                Err(sia_storage::Error::App(m)) if is_object_not_found(&m) => Ok(()),
                Err(e) => Err(format!("delete: {e}")),
            }
        })
        .await
    }

    /// Release slabs left empty by deletes. The indexer does not drop them on its
    /// own, so without this a delete frees nothing the user can see. No cutoff: the
    /// indexer's own spares recently pinned slabs, so an upload in progress keeps its.
    pub async fn prune_slabs(&self) -> Result<(), String> {
        let sdk = self.sdk().await?;
        drive(async move {
            sdk.prune_slabs(None)
                .await
                .map_err(|e| format!("prune: {e}"))
        })
        .await
    }

    /// Give objects back: delete each, then prune once if any delete landed. A delete
    /// alone frees no slab, so this is the one call for reclaiming bytes.
    pub async fn reclaim(&self, ids: Vec<String>) -> Reclaimed {
        let mut out = Reclaimed {
            deleted: 0,
            failed: Vec::new(),
            pruned: Ok(()),
        };
        for id in ids {
            match self.delete_object(&id).await {
                Ok(()) => out.deleted += 1,
                Err(e) => out.failed.push((id, e)),
            }
        }
        if out.deleted > 0 {
            out.pruned = self.prune_slabs().await;
        }
        out
    }

    // -- accounting ------------------------------------------------------------

    pub async fn account_snapshot(&self) -> Result<AccountSnapshot, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            let account = sdk.account().await.map_err(|e| format!("account: {e}"))?;
            let objects = walk_current(&sdk).await?;
            let raw_content_bytes = objects
                .iter()
                .flat_map(|o| o.slabs.iter())
                .map(|s| s.length as u64)
                .sum();
            Ok(AccountSnapshot {
                pinned_data: account.pinned_data,
                pinned_size: account.pinned_size,
                raw_content_bytes,
                max_pinned_data: account.max_pinned_data,
                remaining_storage: account.remaining_storage,
                fetched_at: Utc::now().to_rfc3339(),
            })
        })
        .await
    }

    pub async fn list_pinned_objects(&self) -> Result<Vec<PinnedObjectInfo>, String> {
        let sdk = self.sdk().await?;
        drive(async move {
            Ok(walk_current(&sdk)
                .await?
                .into_iter()
                .map(|o| PinnedObjectInfo {
                    id: o.id,
                    created_at: o.created_at.to_rfc3339(),
                    metadata: metadata_string(o.metadata),
                    slabs: o.slabs,
                })
                .collect())
        })
        .await
    }

    /// One object's slabs by id. `None` when it is not in scope — a normal answer
    /// (repack asks about references that may already be gone), not an error.
    ///
    /// NOT A POSITIVE ANSWER, and nothing may treat it as one: the `.ok()` below drops
    /// the error, so an indexer that could not be reached returns `None` exactly as a
    /// reclaimed object does. That is the empty-versus-unknown conflation this codebase
    /// has paid for three times, sitting in a primitive that looks like the obvious way
    /// to ask whether an object survives. Deciding a snapshot is gone through this would
    /// turn an outage into a published emptiness.
    ///
    /// It cannot simply be fixed here: `sdk.object` maps the typed `AppApiError` — whose
    /// `Api(StatusCode, _)` carries the 404 that would settle it — into a stringified
    /// `Error::App`, so telling "not found" from "unreachable" means matching on a debug
    /// format. A caller that needs the distinction asks `list_pinned_objects`, which
    /// FAILS rather than answering, and matches the id itself; `docsMirror`'s
    /// `snapshotObjectIsGone` is that, and says why there.
    pub async fn get_object_slabs(&self, id: &str) -> Result<Option<PinnedObjectInfo>, String> {
        let hash: Hash256 = id.parse().map_err(|e| format!("bad object id: {e:?}"))?;
        let sdk = self.sdk().await?;
        drive(async move {
            Ok(sdk.object(&hash).await.ok().map(|obj| PinnedObjectInfo {
                id: hash.to_string(),
                created_at: obj.created_at.to_rfc3339(),
                slabs: obj.slabs().to_vec(),
                metadata: metadata_string(obj.metadata),
            }))
        })
        .await
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_packed_upload_sends_thirty_shards_per_slab_begun() {
        let slab = 40 * 1024 * 1024;
        assert_eq!(super::packed_upload_shards(0), 30);
        assert_eq!(super::packed_upload_shards(1), 30);
        assert_eq!(super::packed_upload_shards(slab), 30);
        assert_eq!(super::packed_upload_shards(slab + 1), 60);
        assert_eq!(super::packed_upload_shards(750 * 1024 * 1024), 19 * 30);
    }

    #[test]
    fn a_hashing_reader_reports_the_size_and_hash_of_what_passed() {
        use tokio::io::AsyncReadExt;
        let bytes: Vec<u8> = (0..20_000u32).map(|i| (i % 253) as u8).collect();
        let mut hashing = super::Hashing::new(std::io::Cursor::new(bytes.clone()));
        let mut out = Vec::new();
        futures_lite::future::block_on(hashing.read_to_end(&mut out)).unwrap();
        assert_eq!(out, bytes);
        assert_eq!(hashing.finish(), (20_000, pin_crypto::content_hash(&bytes)));
    }
    use super::*;
    // A bare executor rather than a tokio runtime: none of these reach the network, and
    // `tokio::sync::Mutex` is runtime-agnostic, so there is nothing here that needs a
    // reactor. Keeps the dev-dependency to one tiny crate already in the tree.
    use futures_lite::future::block_on;

    // The AppID derives the object-encryption scope, so changing it silently moves
    // every user's data instead of failing loudly. Pin it to the frontend's APP_KEY.
    #[test]
    fn app_id_matches_the_frontend() {
        assert_eq!(
            app_meta().id.to_string(),
            "f6b7539e181e45ee750a491a58aa8392830a17c402115cf47c6e7dfe9f7ffcb0"
        );
    }

    // Built from the SDK's own error and printed as its object calls print it, so an upgrade
    // that changes the format fails here rather than turning every 404 into a failure.
    fn printed(status: u16, body: &str) -> String {
        let status = http::StatusCode::from_u16(status).unwrap();
        format!("{:?}", sia_storage::AppApiError::Api(status, body.into()))
    }

    #[test]
    fn a_missing_object_reads_as_not_found() {
        assert!(is_object_not_found(&printed(404, "object not found\n")));
    }

    #[test]
    fn a_share_url_whose_object_is_missing_reads_as_not_held() {
        let missing = share_read_error(sia_storage::Error::App(printed(404, "object not found\n")));
        assert!(is_object_not_held(&missing), "{missing}");
        let other = share_read_error(sia_storage::Error::App(printed(500, "object not found\n")));
        assert!(!is_object_not_held(&other), "{other}");
    }

    #[test]
    fn other_indexer_errors_do_not_read_as_not_found() {
        assert!(!is_object_not_found(&printed(404, "404 page not found\n")));
        assert!(!is_object_not_found(&printed(500, "object not found\n")));
        assert!(!is_object_not_found(&printed(500, "internal error\n")));
        assert!(!is_object_not_found(&printed(401, "unauthorized\n")));
        assert!(!is_object_not_found("timed out"));
    }

    #[test]
    fn share_horizon_is_effectively_permanent() {
        assert_eq!(far_future().to_rfc3339(), "9999-12-31T00:00:00+00:00");
    }

    // These descriptors ARE the wire format on both hops, and the frontend consumes
    // them by deserializing straight into its own types — so a field name is as
    // load-bearing as a field value, and getting one wrong is invisible to both
    // compilers. It is how the browser came to read an undefined `itemURL` off a
    // payload that spelled it `itemUrl`: TypeScript cannot see through `JSON.parse`,
    // and Rust has no idea what the other side expects to find.
    //
    // So: assert the exact key set. If a field is renamed or added, this fails here
    // rather than surfacing as a manifest full of undefined URLs.
    #[test]
    fn descriptor_field_names_match_what_the_frontend_reads() {
        let keys = |v: serde_json::Value| {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };

        let uploaded = serde_json::to_value(Uploaded {
            id: "id".into(),
            item_url: "url".into(),
            byte_size: 1,
            content_hash: "b".into(),
        })
        .unwrap();
        // itemURL, not itemUrl — see the field's own note.
        assert_eq!(keys(uploaded), ["byteSize", "contentHash", "id", "itemURL"]);

        let snapshot = serde_json::to_value(AccountSnapshot {
            pinned_data: 1,
            pinned_size: 2,
            raw_content_bytes: 3,
            max_pinned_data: 4,
            remaining_storage: 5,
            fetched_at: "t".into(),
        })
        .unwrap();
        assert_eq!(
            keys(snapshot),
            [
                "fetchedAt",
                "maxPinnedData",
                "pinnedData",
                "pinnedSize",
                "rawContentBytes",
                "remainingStorage",
            ]
        );

        let object = serde_json::to_value(PinnedObjectInfo {
            id: "id".into(),
            created_at: "t".into(),
            metadata: "{}".into(),
            slabs: vec![],
        })
        .unwrap();
        assert_eq!(keys(object), ["createdAt", "id", "metadata", "slabs"]);
    }

    #[test]
    fn io_before_connect_reports_rather_than_panics() {
        block_on(async {
            let session = Session::new();
            assert!(!session.is_connected().await);
            assert!(session.app_key_hex().await.is_none());
            assert_eq!(
                session.download_item("sia://whatever").await.unwrap_err(),
                "Sia is not connected"
            );
            // A well-formed id, because this one parses before it asks for the session
            // — the same order `delete_object` takes.
            assert_eq!(
                session
                    .download_object_by_id(&"ab".repeat(32))
                    .await
                    .unwrap_err(),
                "Sia is not connected"
            );
        });
    }

    // A read by id must report rather than answer when it cannot read, since its whole
    // job is telling a device what its own scope holds. A malformed id is the one way
    // to reach that before any network call.
    #[test]
    fn a_read_by_id_rejects_a_malformed_id() {
        block_on(async {
            let session = Session::new();
            let err = session.download_object_by_id("nope").await.unwrap_err();
            assert!(err.starts_with("bad object id:"), "unexpected: {err}");
        });
    }

    #[test]
    fn connect_rejects_a_malformed_app_key_before_any_network_call() {
        block_on(async {
            let session = Session::new();
            let err = session
                .connect("not-hex", "https://sia.storage")
                .await
                .unwrap_err();
            assert!(err.contains("32-byte hex"), "unexpected: {err}");
        });
    }

    // The typestate makes an out-of-order call unrepresentable at the type level; the
    // session turns that into a reported error rather than a panic when the frontend
    // drives the screens out of sequence.
    #[test]
    fn approval_and_registration_require_a_request_first() {
        block_on(async {
            let session = Session::new();
            assert_eq!(
                session.wait_for_approval().await.unwrap_err(),
                "no connection request in progress"
            );
            let phrase = generate_recovery_phrase();
            assert_eq!(
                session.register(&phrase).await.unwrap_err(),
                "no approved connection to register"
            );
        });
    }

    // Both read an APPROVED connection. Before one exists there is nothing to ask, and
    // answering `false` would tell the recovery screen this is a new account.
    #[test]
    fn the_existing_account_checks_require_an_approved_connection() {
        block_on(async {
            let session = Session::new();
            assert_eq!(
                session.reconnecting().await.unwrap_err(),
                "no approved connection"
            );
            let phrase = generate_recovery_phrase();
            assert_eq!(
                session.matches_existing_app_key(&phrase).await.unwrap_err(),
                "no approved connection"
            );
            let err = session
                .matches_existing_app_key("clearly not a recovery phrase")
                .await
                .unwrap_err();
            assert!(err.starts_with("recovery phrase:"), "unexpected: {err}");
        });
    }

    // Validate locally first, so an obvious typo does not consume the approved builder
    // — which cannot be rebuilt, only re-requested.
    #[test]
    fn register_validates_the_phrase_before_consuming_the_builder() {
        block_on(async {
            let session = Session::new();
            let err = session
                .register("clearly not a recovery phrase")
                .await
                .unwrap_err();
            assert!(err.starts_with("recovery phrase:"), "unexpected: {err}");
        });
    }

    #[test]
    fn generated_phrases_validate() {
        let phrase = generate_recovery_phrase();
        assert_eq!(phrase.split_whitespace().count(), 12);
        assert!(validate_recovery_phrase(&phrase).is_ok());
    }
}
