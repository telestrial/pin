// The Curator — Pin's optional always-on backend agent.
//
// Slice 2: the Curator now brings up an iroh endpoint when started — Pin's
// network identity and reachability layer. This is the transport the eventual
// serve / pull / reconcile loops dial and answer over. It still does no real
// work (no repo, no Sia, no RPC yet); the point of this slice is that "Enable
// curation" produces a real, reachable node with a stable id, and that we can
// read its status in detail. The base desktop app works with this off.
//
// The Curate view surfaces these diagnostics verbatim — it's dev-facing for now
// (eventually user-facing), so we expose as much as is cheap to read: node id,
// relay connection, discovered direct addresses, phase, uptime, last error.
//
// The Curator runs on its OWN owned multi-thread tokio runtime in a dedicated
// thread, rather than Tauri's runtime, so a tokio time driver is guaranteed and
// the agent's lifecycle is fully ours to start and stop.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use std::str::FromStr as _;

use futures_lite::StreamExt as _;
use iroh::{Endpoint, SecretKey, TransportAddr};
use iroh_docs::store::Query;
use iroh_docs::DocTicket;
// Shared with pin-core (the browser engine): both write into the SAME synced doc, so
// the record-key spelling can't diverge — a divergence is a data bug, not untidiness.
use pin_derive::{collection_prefix, record_key, RecordKey};
use tauri::{Emitter, Manager};

use crate::docstore::DocEngine;

/// Shared handle to the running Curator's doc engine. Populated by the Curator loop
/// when the engine comes up and cleared on stop; the `docs_*` IPC commands read it to
/// serve the frontend's record CRUD against the SAME persistent replica the Curator
/// serves over iroh. `None` until the engine has come up.
type DocSlot = Arc<Mutex<Option<Arc<DocEngine>>>>;

/// Shared handle to the running Curator's iroh endpoint, for loops that DIAL rather than
/// only read and write records. Populated when the endpoint binds and cleared on stop, the
/// same way `doc_slot` is — the endpoint is a local in the Curator's own task, and a
/// command-started loop has no other way to reach it.
/// The running endpoints: this identity's published one (`named`) and the unpublished one
/// reads that need no identity go out under (`anyone`).
type EndpointSlot = Arc<Mutex<Option<pin_curator::ReadEndpoints>>>;

/// Shared handle to the running Curator's /hey inbox, so the engagement loop can drain
/// what has been knocked through. Same slot pattern as the endpoint: the inbox is a local
/// in the Curator's own task, and a command-started loop has no other way to reach it.
type InboxSlot = Arc<Mutex<Option<crate::rpc::HeyInbox>>>;

/// What the frontend reads. snake_case fields are renamed to camelCase on the
/// wire for the TS client.
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CuratorStatus {
    /// Whether the Curator agent is currently running.
    pub running: bool,
    /// Coarse lifecycle phase: off | binding | connecting | online | stopping | error.
    pub phase: String,
    /// The iroh EndpointId — this node's stable public-key identity (dial-by-key).
    pub node_id: Option<String>,
    /// Whether we're connected to a relay (reachable for holepunch/fallback).
    pub online: bool,
    /// Relay transport addresses (typically the single home relay).
    pub relays: Vec<String>,
    /// Direct IP transport addresses discovered (LAN + public via STUN).
    pub direct_addrs: Vec<String>,
    /// Any non-relay, non-IP transport addresses (custom transports).
    pub other_addrs: Vec<String>,
    /// Seconds since the endpoint bound, if running.
    pub uptime_secs: Option<u64>,
    /// The Curator's resolvable `did:dht` identity (ed25519, derived from the
    /// recovery phrase — stable across restarts, recoverable on any device).
    pub did_dht: Option<String>,
    /// Result of publishing the did:dht document to Mainline DHT + self-resolve
    /// ("ok …" or "failed: …"); None if not attempted (e.g. docs engine down).
    pub did_dht_published: Option<String>,
    /// The iroh-docs replica namespace ID (the local repo's identifier).
    pub docs_namespace: Option<String>,
    /// Whether the docs store was reopened from disk (true) or created fresh this
    /// run (false) — the visible proof that content survives a restart.
    pub docs_reopened: bool,
    /// Whether the RPC server (ALPN pin-keeper/0) is accepting connections.
    pub rpc_serving: bool,
    /// Result of the one-shot RPC self-test: "ok …" or an error string.
    pub rpc_selftest: Option<String>,
    /// Number of inbound `hey` knocks parked in the inbox awaiting reconcile.
    pub hey_queued: u64,
    /// The last bind/runtime error, if the Curator failed.
    pub last_error: Option<String>,
}

/// Live diagnostics the Curator task writes and `curator_status` reads. `started`
/// is kept here (not serialized) so uptime is computed at read time.
struct Diag {
    phase: &'static str,
    node_id: Option<String>,
    online: bool,
    relays: Vec<String>,
    direct_addrs: Vec<String>,
    other_addrs: Vec<String>,
    did_dht: Option<String>,
    did_dht_published: Option<String>,
    docs_namespace: Option<String>,
    docs_reopened: bool,
    rpc_serving: bool,
    rpc_selftest: Option<String>,
    hey_queued: u64,
    /// The Curator's shareable DocTicket — a browser peer imports it to sync the
    /// Curator's iroh-docs replica. Read out-of-band via `curator_doc_ticket` (kept
    /// off the status payload since it's large and only fetched on demand).
    doc_ticket: Option<String>,
    last_error: Option<String>,
    started: Option<Instant>,
}

impl Diag {
    fn off() -> Self {
        Diag {
            phase: "off",
            node_id: None,
            online: false,
            relays: Vec::new(),
            direct_addrs: Vec::new(),
            other_addrs: Vec::new(),
            did_dht: None,
            did_dht_published: None,
            docs_namespace: None,
            docs_reopened: false,
            rpc_serving: false,
            rpc_selftest: None,
            hey_queued: 0,
            doc_ticket: None,
            last_error: None,
            started: None,
        }
    }
}

#[derive(Default)]
struct Inner {
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    diag: Option<Arc<Mutex<Diag>>>,
    /// Live handle to the running engine's doc, for the `docs_*` commands. A fresh
    /// slot is minted per start (like `diag`), so a stopped loop clearing its old
    /// slot can't clear the current one.
    doc_slot: DocSlot,
    /// Live handle to the running endpoint, for loops that dial (delivery).
    endpoint_slot: EndpointSlot,
    /// Live handle to the /hey inbox, for the loop that drains it (engagement).
    inbox_slot: InboxSlot,
    /// Abort handles for the background loops (pull, keep-alive, instance, identity,
    /// repack). They run forever and hold doc handles, so stopping the Curator means
    /// stopping them — otherwise they outlive it and keep its store open.
    loops: Vec<tokio::task::AbortHandle>,
}

impl Inner {
    /// Stop the Curator: signal the loop thread, wait for it, abort the background
    /// loops, and drop the shared engine handle. Waiting matters — the store's files
    /// stay open until the thread that owns it has actually wound down.
    fn shut_down(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        for l in self.loops.drain(..) {
            l.abort();
        }
        *self.doc_slot.lock().unwrap() = None;
        *self.endpoint_slot.lock().unwrap() = None;
        *self.inbox_slot.lock().unwrap() = None;
    }
}

/// Tauri-managed state holding the running Curator, if any.
#[derive(Default)]
pub struct CuratorState(Mutex<Inner>);

impl CuratorState {
    /// A handle the identity loop reports through, so its result reaches the Curate
    /// page's diagnostics the same way the startup publish used to.
    fn report_handle(&self) -> impl Fn(String) + Send + Sync + 'static {
        let diag = self.0.lock().unwrap().diag.clone();
        move |note: String| {
            if let Some(d) = &diag {
                d.lock().unwrap().did_dht_published = Some(note);
            }
        }
    }

    fn snapshot(inner: &Inner) -> CuratorStatus {
        let running = inner.running.load(Ordering::SeqCst);
        match &inner.diag {
            Some(diag) => {
                let d = diag.lock().unwrap();
                CuratorStatus {
                    running,
                    phase: d.phase.to_string(),
                    node_id: d.node_id.clone(),
                    online: d.online,
                    relays: d.relays.clone(),
                    direct_addrs: d.direct_addrs.clone(),
                    other_addrs: d.other_addrs.clone(),
                    uptime_secs: d.started.map(|t| t.elapsed().as_secs()),
                    did_dht: d.did_dht.clone(),
                    did_dht_published: d.did_dht_published.clone(),
                    docs_namespace: d.docs_namespace.clone(),
                    docs_reopened: d.docs_reopened,
                    rpc_serving: d.rpc_serving,
                    rpc_selftest: d.rpc_selftest.clone(),
                    hey_queued: d.hey_queued,
                    last_error: d.last_error.clone(),
                }
            }
            None => CuratorStatus {
                running,
                phase: "off".to_string(),
                node_id: None,
                online: false,
                relays: Vec::new(),
                direct_addrs: Vec::new(),
                other_addrs: Vec::new(),
                uptime_secs: None,
                did_dht: None,
                did_dht_published: None,
                docs_namespace: None,
                docs_reopened: false,
                rpc_serving: false,
                rpc_selftest: None,
                hey_queued: 0,
                last_error: None,
            },
        }
    }
}

/// The Sia identity handed over by the frontend (which already unlocked it). The
/// AppKey is the one root secret: it derives the docs namespace + author and the
/// did:dht identity keypair.
///
/// No indexer URL here on purpose. The Curator does no Sia I/O of its own — doc
/// durability on Sia is the encrypted snapshot in `lib/docsMirror.ts` (which reads
/// the doc through the same `docs.ts` seam that routes to this replica on desktop,
/// and publishes a pkarr locator so it's recoverable from the recovery phrase
/// alone), and cross-user reads go through per-channel locators. If the Curator
/// ever does need native Sia access, `sia.rs` already owns a connected `Sdk`.
pub struct SiaCreds {
    pub app_key_hex: String,
}

#[tauri::command]
pub fn start_curator(
    app: tauri::AppHandle,
    state: tauri::State<CuratorState>,
    app_key_hex: Option<String>,
    pkarr_relays: Vec<String>,
    iroh_relays: Vec<String>,
) -> CuratorStatus {
    let mut inner = state.0.lock().unwrap();
    if inner.running.load(Ordering::SeqCst) {
        return CuratorState::snapshot(&inner);
    }
    // Required, where the AppKey beside it is optional: a node with no repo is a
    // diagnosable state, and a node bound to relays nobody chose is one that works
    // while reaching somewhere else entirely.
    let relays = match pin_rpc::relays::Relays::parse(&pkarr_relays, &iroh_relays) {
        Ok(relays) => relays,
        Err(e) => {
            let diag = Arc::new(Mutex::new(Diag::off()));
            {
                let mut d = diag.lock().unwrap();
                d.phase = "error";
                d.last_error = Some(e);
            }
            inner.diag = Some(diag);
            return CuratorState::snapshot(&inner);
        }
    };
    // Joining Mainline takes seconds; start it before the loops' first lookups need it.
    pin_pkarr::warm_up();
    // The frontend passes the already-unlocked Sia AppKey; it's the seed the docs
    // namespace and the did:dht identity derive from. Without it the node still
    // binds, it just has no repo (surfaced in diagnostics, not fatal).
    let creds = match app_key_hex {
        Some(app_key_hex) if !app_key_hex.is_empty() => Some(SiaCreds { app_key_hex }),
        _ => None,
    };
    // Reap any previously-stopped thread before starting fresh.
    if let Some(handle) = inner.handle.take() {
        let _ = handle.join();
    }

    // The Curator's local data dir — local (not roaming) app data, so the
    // per-machine secrets (iroh node key, repo signing key) live here and are
    // never synced to a second device. Kept in one dir for the future encrypted
    // local vault.
    let data_dir = app
        .path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join("curator"));

    let running = Arc::new(AtomicBool::new(true));
    let diag = Arc::new(Mutex::new(Diag::off()));
    let doc_slot: DocSlot = Arc::new(Mutex::new(None));
    let endpoint_slot: EndpointSlot = Arc::new(Mutex::new(None));
    let inbox_slot: InboxSlot = Arc::new(Mutex::new(None));
    {
        let mut d = diag.lock().unwrap();
        d.phase = "binding";
    }
    inner.running = running.clone();
    inner.diag = Some(diag.clone());
    inner.doc_slot = doc_slot.clone();
    inner.endpoint_slot = endpoint_slot.clone();
    inner.inbox_slot = inbox_slot.clone();
    inner.handle = Some(thread::spawn(move || {
        run_curator(
            running,
            diag,
            doc_slot,
            endpoint_slot,
            inbox_slot,
            data_dir,
            creds,
            relays,
        )
    }));

    CuratorState::snapshot(&inner)
}

/// Stop the Curator and delete everything it keeps on disk.
///
/// For the full reset, which otherwise clears Sia, the atproto-era records, and the
/// browser's storage — but not this, because it lives outside the webview entirely.
/// Restoring the same recovery phrase then reopened the same namespace with the old
/// replica still in it: channels that no longer exist, publish pointers naming Sia
/// objects the reset had deleted, and every one of them riding along in each new Sia
/// snapshot. A reset that leaves state behind is worse than no reset, because what it
/// leaves is inconsistent with everything around it.
///
/// The stop has to come first and has to finish: the docs store holds these files
/// open, and Windows won't delete a file out from under a live handle. Deleting the
/// whole directory takes the per-device iroh node key with it, which is right — a
/// reset device should look like a new one, and the node key is minted per device
/// rather than recovered.
#[tauri::command]
pub fn curator_reset(
    app: tauri::AppHandle,
    state: tauri::State<CuratorState>,
) -> Result<(), String> {
    {
        let mut inner = state.0.lock().unwrap();
        inner.shut_down();
        inner.diag = None;
    }

    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("no app data dir: {e}"))?
        .join("curator");
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        // Nothing to remove is the goal state, not a failure.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("remove {}: {e}", dir.display())),
    }
}

#[tauri::command]
pub fn curator_status(state: tauri::State<CuratorState>) -> CuratorStatus {
    CuratorState::snapshot(&state.0.lock().unwrap())
}

/// The Curator's shareable DocTicket, or `None` until the doc engine is up and has
/// produced one. A browser peer imports this to sync the Curator's iroh-docs replica.
#[tauri::command]
pub fn curator_doc_ticket(state: tauri::State<CuratorState>) -> Option<String> {
    let inner = state.0.lock().unwrap();
    inner
        .diag
        .as_ref()
        .and_then(|d| d.lock().unwrap().doc_ticket.clone())
}

// --- Record CRUD over IPC (the desktop transport for src/lib/docs.ts) --------
//
// These serve the frontend's doc-engine surface against the Curator's OWN persistent
// replica — the same one it serves over iroh — instead of the ephemeral in-webview
// wasm replica. Record identity + value semantics MUST match pin-core (src/lib.rs):
// key = `collection/rkey` bytes, value = opaque bytes (the app's encrypted blob),
// scoped to the doc's derived author. Every command errors cleanly ("Curator is not
// running") when the engine is down, so callers degrade rather than hang.
//
// Slice A: these exist and are proven by a dev self-test; docs.ts doesn't route here
// yet. Byte values ride as plain JSON arrays — fine at record scale (settings /
// channel manifests are KB, media bytes live on Sia) — not the raw-body path sia.rs
// needs for multi-MB uploads.

/// Clone out the running engine handle without holding the state lock across an await.
/// `Err` until the engine has come up.
pub(crate) fn current_engine(state: &CuratorState) -> Result<Arc<DocEngine>, String> {
    let slot = state.0.lock().unwrap().doc_slot.clone();
    let engine = slot.lock().unwrap().clone();
    engine.ok_or_else(|| "Curator is not running".to_string())
}

/// The running Curator's endpoints, or `None` before they are up — what a read dials a peer
/// from, picking between them by what it reads.
pub(crate) fn current_readers(state: &CuratorState) -> Option<pin_curator::ReadEndpoints> {
    let slot = state.0.lock().unwrap().endpoint_slot.clone();
    let readers = slot.lock().unwrap().clone();
    readers
}

/// The network the crawl reads people through: their own instances first when this Curator's
/// endpoint is up, the DHT and Sia otherwise or as well.
fn crawl_network(
    curator: &CuratorState,
    engine: &DocEngine,
    sia: Arc<pin_sia::Session>,
) -> pin_curator::net::LiveNetwork {
    let net = pin_curator::net::LiveNetwork::new(sia);
    // A directory is public, so the crawl reads people without saying who is reading.
    match current_readers(curator) {
        Some(readers) => net.with_peers(pin_curator::net::PeerRoute {
            readers,
            doc: engine.doc.clone(),
            blobs: (*engine.blobs).clone(),
            author_id: engine.author_id,
        }),
        None => net,
    }
}

/// The running engine's namespace id (the doc's public identifier), or `None` if the
/// engine isn't up — the desktop equivalent of pin-core's `open` return value.
#[tauri::command]
pub fn docs_namespace(state: tauri::State<CuratorState>) -> Option<String> {
    current_engine(&state).ok().map(|e| e.namespace_id.clone())
}

/// Seat a person in one of this identity's members-only channels and seal their invitation.
#[tauri::command]
pub async fn members_invite(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    channel_key: Vec<u8>,
    did: String,
    enc_key_b64: String,
    now_iso: String,
) -> Result<pin_channel::tree::Seat, String> {
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key must be 64 hex chars")?;
    let key: [u8; 32] = channel_key
        .try_into()
        .map_err(|_| "channel key must be 32 bytes".to_string())?;
    let enc_key: [u8; 32] = pin_crypto::b64_decode(&enc_key_b64)
        .and_then(|b| b.try_into().ok())
        .ok_or("encryption key must be 32 bytes of base64")?;
    let engine = current_engine(&state)?;
    let blobs = (*engine.blobs).clone();
    pin_curator::members::invite(
        &engine.doc,
        &blobs,
        engine.author_id,
        &app_key,
        &key,
        &did,
        &enc_key,
        &now_iso,
        &engine.asks,
    )
    .await
}

/// Ask to read a private channel, or withdraw the request, as this identity.
#[tauri::command]
pub async fn access_request(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    channel_key: Vec<u8>,
    author: String,
    withdrawn: bool,
    now_iso: String,
) -> Result<pin_channel::request::Request, String> {
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key must be 64 hex chars")?;
    let key: [u8; 32] = channel_key
        .try_into()
        .map_err(|_| "channel key must be 32 bytes".to_string())?;
    let engine = current_engine(&state)?;
    pin_curator::access::request_access(
        &engine.doc,
        engine.author_id,
        &app_key,
        &key,
        &author,
        withdrawn,
        &now_iso,
        &engine.asks,
    )
    .await
}

/// Approve a standing request to read one of this identity's private channels.
#[tauri::command]
pub async fn access_approve(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    channel_key: Vec<u8>,
    did: String,
    now_iso: String,
) -> Result<pin_channel::tree::Seat, String> {
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key must be 64 hex chars")?;
    let key: [u8; 32] = channel_key
        .try_into()
        .map_err(|_| "channel key must be 32 bytes".to_string())?;
    let engine = current_engine(&state)?;
    let blobs = (*engine.blobs).clone();
    pin_curator::access::approve(
        &engine.doc,
        &blobs,
        engine.author_id,
        &app_key,
        &key,
        &did,
        &now_iso,
        &engine.asks,
    )
    .await
}

/// Deny a standing request to read one of this identity's private channels.
#[tauri::command]
pub async fn access_deny(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    channel_id: String,
    did: String,
) -> Result<(), String> {
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key must be 64 hex chars")?;
    let engine = current_engine(&state)?;
    let blobs = (*engine.blobs).clone();
    pin_curator::access::deny(
        &engine.doc,
        &blobs,
        engine.author_id,
        &app_key,
        &channel_id,
        &did,
        &engine.asks,
    )
    .await
}

/// Take a person out of one of this identity's members-only channels.
#[tauri::command]
pub async fn members_remove(
    state: tauri::State<'_, CuratorState>,
    channel_id: String,
    did: String,
    now_iso: String,
) -> Result<usize, String> {
    let engine = current_engine(&state)?;
    let blobs = (*engine.blobs).clone();
    pin_curator::members::remove(
        &engine.doc,
        &blobs,
        engine.author_id,
        &channel_id,
        &did,
        &now_iso,
        &engine.asks,
    )
    .await
}

#[tauri::command]
pub async fn docs_put_record(
    state: tauri::State<'_, CuratorState>,
    collection: String,
    rkey: String,
    value: Vec<u8>,
) -> Result<(), String> {
    let engine = current_engine(&state)?;
    engine
        .doc
        .set_bytes(engine.author_id, record_key(&collection, &rkey), value)
        .await
        .map_err(|e| format!("set_bytes: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn docs_get_record(
    state: tauri::State<'_, CuratorState>,
    collection: String,
    rkey: String,
) -> Result<Option<Vec<u8>>, String> {
    let engine = current_engine(&state)?;
    let entry = engine
        .doc
        .get_exact(engine.author_id, record_key(&collection, &rkey), false)
        .await
        .map_err(|e| format!("get_exact: {e}"))?;
    match entry {
        None => Ok(None),
        Some(e) => {
            let bytes = engine
                .blobs
                .get_bytes(e.content_hash())
                .await
                .map_err(|e| format!("get_bytes: {e}"))?;
            Ok(Some(bytes.to_vec()))
        }
    }
}

/// Everyone the mention picker can offer, ranked with the people in `context` first — the
/// desktop half of pin-core's `mention_candidates`, over the Curator's own doc.
#[tauri::command]
pub async fn curator_mention_candidates(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    context: Vec<String>,
) -> Result<Vec<pin_curator::people::MentionCandidate>, String> {
    let engine = current_engine(&state)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    pin_curator::people::mention_candidates(
        &engine.doc,
        &engine.blobs,
        engine.author_id,
        &app_key,
        &context,
    )
    .await
}

/// One page of this identity's Activity, as JSON — the desktop half of pin-core's
/// `activity_page`, over the Curator's own doc.
#[tauri::command]
pub async fn curator_activity_page(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    offset: u32,
    limit: u32,
) -> Result<String, String> {
    let engine = current_engine(&state)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let page = pin_curator::activity::activity_page(
        &engine.doc,
        &engine.blobs,
        engine.author_id,
        &own_did,
        offset as usize,
        limit as usize,
    )
    .await?;
    serde_json::to_string(&page).map_err(|e| format!("encode activity: {e}"))
}

/// Everything this identity has muted and blocked, as JSON — the desktop half of pin-core's
/// `moderation_read`.
#[tauri::command]
pub async fn curator_moderation_read(
    state: tauri::State<'_, CuratorState>,
) -> Result<String, String> {
    let engine = current_engine(&state)?;
    let held =
        pin_curator::moderation::read_moderation(&engine.doc, &engine.blobs, engine.author_id)
            .await?;
    serde_json::to_string(&held).map_err(|e| format!("encode moderation: {e}"))
}

/// Put one entry on a moderation list or take it off — the desktop half of pin-core's
/// `moderation_set`.
#[tauri::command]
pub async fn curator_moderation_set(
    state: tauri::State<'_, CuratorState>,
    list: String,
    id: String,
    on: bool,
    at: String,
) -> Result<bool, String> {
    let engine = current_engine(&state)?;
    pin_curator::moderation::set(
        &engine.doc,
        &engine.blobs,
        engine.author_id,
        &list,
        &id,
        on,
        &at,
    )
    .await
}

/// Mark what a page of Activity showed as seen — the desktop half of pin-core's
/// `activity_mark_shown`.
#[tauri::command]
pub async fn curator_activity_mark_shown(
    state: tauri::State<'_, CuratorState>,
    items_json: String,
) -> Result<u32, String> {
    let engine = current_engine(&state)?;
    pin_curator::activity::mark_shown(&engine.doc, &engine.blobs, engine.author_id, &items_json)
        .await
        .map(|n| n as u32)
}

/// The gesture command's context, from the running engine.
fn gesture_ctx(
    state: &CuratorState,
    app_key_hex: &str,
) -> Result<pin_curator::GestureContext, String> {
    let engine = current_engine(state)?;
    let app_key = pin_derive::decode_app_key(app_key_hex).ok_or("app key hex must be 32 bytes")?;
    Ok(pin_curator::GestureContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        app_key,
        asks: engine.asks.clone(),
    })
}

/// The running engine's context, acting as the identity it was opened with.
fn engine_ctx(state: &CuratorState) -> Result<pin_curator::GestureContext, String> {
    let engine = current_engine(state)?;
    Ok(pin_curator::GestureContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        app_key: engine.app_key,
        asks: engine.asks.clone(),
    })
}

/// Run a command from the Curator's API (`pin_curator::api`). The answer is the API's JSON,
/// errors included; this fails only when there is no Curator to ask.
#[tauri::command]
pub async fn curator_call(
    app: tauri::AppHandle,
    state: tauri::State<'_, CuratorState>,
    staging: tauri::State<'_, crate::staging::StagingState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    request: String,
) -> Result<String, String> {
    let ctx = engine_ctx(&state)?;
    let sia = sia.session();
    // A store that will not open fails only the commands that name staged files: they are
    // refused for holding none here.
    let staging = staging
        .get(&app)
        .await
        .inspect_err(|e| log::warn!("curator staging: {e}"))
        .ok();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Ok(pin_curator::api::call_staged(&ctx, staging.as_deref(), Some(&sia), &request, &now).await)
}

/// Answer a read from the Curator's API.
#[tauri::command]
pub async fn curator_read(
    state: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    request: String,
) -> Result<String, String> {
    let ctx = engine_ctx(&state)?;
    let readers = current_readers(&state);
    let now = now_iso();
    // On the Sia runtime, whose drivers the SDK's own background work needs: the account and
    // channel reads reach Sia.
    sia.run(move |session| async move {
        let net = pin_curator::api::ReadNetwork {
            sia: session,
            readers,
        };
        Ok(pin_curator::api::read_with(&ctx, Some(&net), &request, &now).await)
    })
    .await
}

/// The collections a read depends on, so the client can read again when one changes.
#[tauri::command]
pub fn curator_read_collections(request: String) -> Result<Vec<String>, String> {
    let read: pin_curator::api::Read = serde_json::from_str(&request).map_err(|e| e.to_string())?;
    Ok(pin_curator::api::read_collections(&read)
        .into_iter()
        .map(String::from)
        .collect())
}

/// Make a gesture — like, pin, repost — on the item the frontend names, and ask delivery
/// and the directory to run now. Answers whether a record was written.
#[tauri::command]
pub async fn curator_endorse(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    kind: String,
    item_json: String,
    reference: Option<String>,
    now: String,
) -> Result<bool, String> {
    let ctx = gesture_ctx(&state, &app_key_hex)?;
    let (target, version) = pin_curator::item_from_json(&item_json)?;
    pin_curator::endorse(&ctx, &kind, &target, &version, reference.as_deref(), &now)
        .await
        .inspect_err(|e| log::warn!("curator gesture: {kind}: {e}"))
}

/// Ask the deliver, identity and engagement loops to run now — after an own act's record was
/// deleted some way other than through its command, as the web's withdrawal ledger retries
/// one.
#[tauri::command]
pub fn curator_ask_after_own_act(state: tauri::State<'_, CuratorState>) -> Result<(), String> {
    let engine = current_engine(&state)?;
    engine.asks.deliver();
    engine.asks.publish_directory();
    engine.asks.engage();
    Ok(())
}

/// Withdraw a gesture, and ask delivery and the directory to run now.
#[tauri::command]
pub async fn curator_withdraw(
    state: tauri::State<'_, CuratorState>,
    app_key_hex: String,
    kind: String,
    item_json: String,
) -> Result<(), String> {
    let ctx = gesture_ctx(&state, &app_key_hex)?;
    let (target, _) = pin_curator::item_from_json(&item_json)?;
    pin_curator::withdraw(&ctx, &kind, &target)
        .await
        .inspect_err(|e| log::warn!("curator gesture: withdraw {kind}: {e}"))
}

#[tauri::command]
pub async fn docs_delete_record(
    state: tauri::State<'_, CuratorState>,
    collection: String,
    rkey: String,
) -> Result<(), String> {
    let engine = current_engine(&state)?;
    engine
        .doc
        .del(engine.author_id, record_key(&collection, &rkey))
        .await
        .map_err(|e| format!("del: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn docs_list_records(
    state: tauri::State<'_, CuratorState>,
    collection: String,
) -> Result<Vec<String>, String> {
    let engine = current_engine(&state)?;
    let prefix = collection_prefix(&collection);
    let mut stream = Box::pin(
        engine
            .doc
            .get_many(Query::all().build())
            .await
            .map_err(|e| format!("get_many: {e}"))?,
    );
    let mut out = Vec::new();
    while let Some(res) = stream.next().await {
        let entry = res.map_err(|e| format!("entry: {e}"))?;
        let key = String::from_utf8_lossy(entry.key());
        if let Some(rkey) = key.strip_prefix(&prefix) {
            out.push(rkey.to_string());
        }
    }
    Ok(out)
}

/// Every record in the Curator's doc, as `{collection, rkey}` pairs.
///
/// Split here, by the same `pin_derive::RecordKey` the wasm engine uses, so the
/// frontend gets one shape from either transport instead of splitting keys itself in
/// each. Non-record keys are skipped rather than failing the listing.
#[tauri::command]
pub async fn docs_list_all(
    state: tauri::State<'_, CuratorState>,
) -> Result<Vec<RecordKey>, String> {
    let engine = current_engine(&state)?;
    let mut stream = Box::pin(
        engine
            .doc
            .get_many(Query::all().build())
            .await
            .map_err(|e| format!("get_many: {e}"))?,
    );
    let mut out = Vec::new();
    while let Some(res) = stream.next().await {
        let entry = res.map_err(|e| format!("entry: {e}"))?;
        if let Some(parsed) = RecordKey::parse(&String::from_utf8_lossy(entry.key())) {
            out.push(parsed);
        }
    }
    Ok(out)
}

// --- Channel-doc CRUD over IPC (author half) ---------------------------------
//
// The desktop transport for the channel-doc surface pin-core exports to the browser.
// Same record keys, same opaque values, same read semantics — desktop and web sync the
// SAME channel docs, so these can't drift from pin-core (the logic lives in
// docstore.rs; these are thin wrappers). The subscriber half (importing a read ticket
// and surfacing live events) needs an event channel out to the frontend and lands next.

#[tauri::command]
pub async fn docs_open_channel(
    state: tauri::State<'_, CuratorState>,
    ns_seed_hex: String,
) -> Result<String, String> {
    current_engine(&state)?.open_channel(&ns_seed_hex).await
}

#[tauri::command]
pub async fn docs_share_channel(
    state: tauri::State<'_, CuratorState>,
    ns_id: String,
) -> Result<String, String> {
    current_engine(&state)?.share_channel(&ns_id).await
}

#[tauri::command]
pub async fn docs_put_channel_record(
    state: tauri::State<'_, CuratorState>,
    ns_id: String,
    collection: String,
    rkey: String,
    value: Vec<u8>,
) -> Result<(), String> {
    current_engine(&state)?
        .put_channel_record(&ns_id, &collection, &rkey, value)
        .await
}

#[tauri::command]
pub async fn docs_get_channel_record(
    state: tauri::State<'_, CuratorState>,
    ns_id: String,
    collection: String,
    rkey: String,
) -> Result<Option<Vec<u8>>, String> {
    current_engine(&state)?
        .get_channel_record(&ns_id, &collection, &rkey)
        .await
}

#[tauri::command]
pub async fn docs_delete_channel_record(
    state: tauri::State<'_, CuratorState>,
    ns_id: String,
    collection: String,
    rkey: String,
) -> Result<(), String> {
    current_engine(&state)?
        .delete_channel_record(&ns_id, &collection, &rkey)
        .await
}

/// The Tauri event a channel doc's `LiveEvent`s are forwarded on. The desktop
/// counterpart of the JS callback pin-core invokes in the browser — IPC can't take a
/// callback, so the frontend listens for this instead. Same three fields either way,
/// so one handler serves both transports.
pub const CHANNEL_DOC_EVENT: &str = "pin:channel-doc";

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ChannelDocEvent {
    ns_id: String,
    /// One of `pin_derive`'s `EV_*` kinds — the shared vocabulary, so the frontend's
    /// switch behaves identically whichever engine produced the event.
    kind: String,
    /// The entry key the event concerns, empty when it isn't about one entry.
    key: String,
}

/// Subscriber side: import a channel's read ticket into the Curator's engine and
/// live-sync it. `LiveEvent`s are forwarded to the frontend as `CHANNEL_DOC_EVENT`.
///
/// A channel doc's whole point is that the frontend reacts to a remote write, so the
/// events have to get out. Doing this by polling on desktop instead would leave web
/// on push and desktop on poll. (The identity doc has its own feed — see
/// `docs_subscribe_changes` — which is why `curator_start_sync` doesn't surface
/// events of its own: reconciling and reporting are separate jobs.)
#[tauri::command]
pub async fn docs_import_channel(
    app: tauri::AppHandle,
    state: tauri::State<'_, CuratorState>,
    ticket: String,
) -> Result<String, String> {
    let engine = current_engine(&state)?;
    engine
        .import_channel(&ticket, move |ns_id, kind, key| {
            // A failed emit (no window yet, window torn down) is not worth killing the
            // pump for — the next event tries again, and the frontend re-reads on its
            // own cadence regardless.
            let _ = app.emit(
                CHANNEL_DOC_EVENT,
                ChannelDocEvent {
                    ns_id: ns_id.to_string(),
                    kind: kind.to_string(),
                    key: key.to_string(),
                },
            );
        })
        .await
}

/// The Tauri event the Curator's own doc changes are reported on — the desktop
/// transport for pin-core's `subscribe_doc_changes` callback. Same three fields
/// either way, so one frontend handler serves both.
pub const DOC_CHANGE_EVENT: &str = "pin:doc-change";

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DocChangeEvent {
    /// The record's collection, or empty for stream-level events.
    collection: String,
    /// The record's key within its collection, or empty for stream-level events.
    rkey: String,
    /// One of `pin_derive`'s `EV_*` kinds — the shared vocabulary.
    kind: String,
}

/// Start reporting changes to the Curator's own doc on `DOC_CHANGE_EVENT`.
///
/// This is what lets the frontend stop polling. The Curator writes to its doc on its
/// own schedule — syncing a peer device in, and increasingly its own background work —
/// and before this the only way for the UI to notice was a timer per interested
/// feature. Now the engine says what moved and the UI re-reads that.
///
/// Idempotent (the engine keeps one pump), so a remounting caller can just call it.
#[tauri::command]
pub async fn docs_subscribe_changes(
    app: tauri::AppHandle,
    state: tauri::State<'_, CuratorState>,
) -> Result<(), String> {
    current_engine(&state)?
        .subscribe_changes(move |collection, rkey, kind| {
            // A failed emit (window hidden to tray, torn down, not up yet) isn't worth
            // killing the pump for. It does mean changes during that window go
            // unannounced — which is why consumers still read once on mount: push for
            // speed, pull for truth.
            let _ = app.emit(
                DOC_CHANGE_EVENT,
                DocChangeEvent {
                    collection: collection.to_string(),
                    rkey: rkey.to_string(),
                    kind: kind.to_string(),
                },
            );
        })
        .await
}

/// How often a pull pass runs. Slow on purpose: a pass is network work per subscribed
/// channel, and the ladder's top rung (a live-synced channel doc) already delivers a
/// reachable author's writes by push. This is the floor under the authors who aren't.
const PULL_CADENCE: std::time::Duration = std::time::Duration::from_secs(90);

/// Start the Curator's subscription pull loop.
///
/// This is the half of the Curator that stopped working when the window closed, back
/// when the loop was a React effect. Here it outlives the webview: the desktop keeps
/// subscribed channels current while hidden to tray, which is what makes a phone or a
/// browser tab find the cache already warm.
///
/// Placed on the Sia runtime rather than Tauri's, because a pass downloads manifests
/// and the SDK's background work has to land somewhere with the IO drivers to serve it.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_pull(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.pull_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::PullContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        sia: sia.session(),
        app_key,
        asks: engine.asks.clone(),
        // Set beside the doc slot with no await between, so it is up whenever the engine is.
        readers: current_readers(&curator),
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_pull_loop(ctx, PULL_CADENCE, now_iso, |result| match result {
            Ok(o) => {
                let c = &o.climb;
                // A climb that reaches no key prints every pass it keeps failing, with why:
                // a member waiting on a key is otherwise indistinguishable from one whose
                // climb has nothing to do.
                if o.cached > 0
                    || o.gone > 0
                    || o.unresolved > 0
                    || o.dropped > 0
                    || o.failed > 0
                    || o.tallies > 0
                    || o.threads > 0
                    || c.climbed > 0
                    || !c.problems.is_empty()
                {
                    log::info!(
                        "curator pull: cached {} from-peer {} unresolved {} failed {} dropped {} gone {} dormant {} tallies {} threads {} | climb: climbed {} refused {} failed {} unreachable {} unpublished {} gone {}{}",
                        o.cached,
                        o.from_peer,
                        o.unresolved,
                        o.failed,
                        o.dropped,
                        o.gone,
                        o.dormant,
                        o.tallies,
                        o.threads,
                        c.climbed,
                        c.refused,
                        c.failed,
                        c.unreachable,
                        c.unpublished,
                        c.gone,
                        if c.problems.is_empty() {
                            String::new()
                        } else {
                            format!(" | {}", c.problems.join("; "))
                        }
                    );
                }
            }
            // Expected while the engine warms up (no settings record yet, Sia not
            // connected), so this is a note rather than an alarm.
            Err(e) => log::warn!("curator pull: {e}"),
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often a keep-alive pass runs.
///
/// Sized against the DHT, not against how often anything changes: a pkarr record ages
/// off Mainline in a couple of hours, so this has to come round several times inside
/// that window to survive a missed pass or two. A pass re-signs one small packet per
/// owned channel and touches no bytes, so being early costs nothing and being late
/// costs the channel its discoverability.
/// How often the Curator looks for slabs worth collapsing.
///
/// Slow on purpose. Waste accumulates a slab at a time and a pass moves real bytes
/// over the network — the same connection publishing and reading need — so there is
/// nothing to gain from hurrying and something to lose.
const REPACK_CADENCE: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// Start the Curator's repack loop.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_repack(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.repack_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::RepackContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        sia: sia.session(),
        app_key,
        asks: engine.asks.clone(),
    };
    let loop_handle =
        sia.detach(async move {
            pin_curator::run_repack_loop(
                ctx,
                REPACK_CADENCE,
                || chrono::Utc::now().timestamp(),
                || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                |result| match result {
                    Ok(Some(o)) => log::info!(
                    "curator repack: reclaimed {} slabs, moved {} objects ({} channels, {} pins)",
                    o.reclaimed_slabs, o.moved, o.channels, o.pins
                ),
                    // Nothing worth doing is the ordinary case; saying so every 20 minutes
                    // would bury the passes that did something.
                    Ok(None) => {}
                    Err(e) => log::warn!("curator repack: {e}"),
                },
            )
            .await
        });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// Start the Curator's pending-command loop, which finishes what a command accepted
/// (`pin_curator::pending`): a delete taken down everywhere, its bytes freed.
///
/// Needs the Sia session, since finishing is commits and deletes. Idempotent.
#[tauri::command]
pub async fn curator_start_pending(
    app: tauri::AppHandle,
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    staging: tauri::State<'_, crate::staging::StagingState>,
    progress: tauri::State<'_, ProgressState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.pending_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::PendingContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        app_key,
        asks: engine.asks.clone(),
        publisher: pin_curator::SiaPublisher {
            own: pin_curator::OwnManifestContext {
                doc: engine.doc.clone(),
                blobs: (*engine.blobs).clone(),
                author_id: engine.author_id,
                app_key,
                sia: sia.session(),
                asks: engine.asks.clone(),
            },
            // What a pin reads a channel through: the crawl's network, as a visit reads.
            reader: pin_curator::DiscoverContext {
                doc: engine.doc.clone(),
                blobs: (*engine.blobs).clone(),
                author_id: engine.author_id,
                net: crawl_network(&curator, &engine, sia.session()),
                app_key,
                asks: engine.asks.clone(),
            },
        },
        // Without a store it finishes everything but uploads of files staged here.
        staging: staging
            .get(&app)
            .await
            .inspect_err(|e| log::warn!("curator staging: {e}"))
            .ok(),
        progress: progress.0.clone(),
    };
    let restored = pin_curator::restore::status(&engine.author_id);
    let loop_handle = sia.detach(async move {
        // Publishes current state, so not before the doc is put back (`pin_curator::restore`).
        restored.core_back().await;
        pin_curator::run_pending_loop(
            ctx,
            || chrono::Utc::now().timestamp(),
            || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            |result| {
                // Each command logs its own outcome; a pass says only that it failed whole.
                if let Err(e) = result {
                    log::warn!("curator pending: {e}");
                }
            },
        )
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

const KEEP_ALIVE_CADENCE: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Start the Curator's locator keep-alive loop.
///
/// Needs no Sia session: republishing re-signs a pointer that already names its object.
/// Still placed on the Sia runtime, which is the long-lived one the Curator owns.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_keep_alive(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.keep_alive_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::KeepAliveContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        app_key,
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_keep_alive_loop(ctx, KEEP_ALIVE_CADENCE, |result| match result {
            Ok(o) => {
                let quiet = o.refreshed == 0
                    && o.unknown == 0
                    && o.failed == 0
                    && o.tallies_refreshed == 0
                    && o.tallies_failed == 0
                    && o.members_refreshed == 0
                    && o.members_failed == 0
                    && o.settings == pin_curator::SettingsLocator::Unknown;
                if !quiet {
                    log::info!(
                        "curator keep-alive: refreshed {} unknown {} failed {} tallies {} tallies-failed {} members {} members-failed {} settings {:?}",
                        o.refreshed,
                        o.unknown,
                        o.failed,
                        o.tallies_refreshed,
                        o.tallies_failed,
                        o.members_refreshed,
                        o.members_failed,
                        o.settings
                    );
                }
            }
            // Expected while the engine warms up (no settings record yet).
            Err(e) => log::warn!("curator keep-alive: {e}"),
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often each owned channel's manifest is copied into its doc and its ticket
/// re-minted. Matches the frontend cadence it replaces — the ticket is the perishable
/// half (addresses drift, records age off), and the copy is a no-op when nothing moved.
const CHANNEL_DOC_CADENCE: std::time::Duration = std::time::Duration::from_secs(4 * 60);

/// Start the channel-doc serve loop — serve each owned channel as a live replica and
/// keep a read ticket for it published, so subscribers are pushed new posts.
///
/// Needs no Sia session: the manifest is copied out of the main doc as sealed bytes,
/// so the loop never resolves anything and never sees a channel's content.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_channel_docs(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.channel_doc_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::ChannelDocContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        docs: engine.docs.api().clone(),
        endpoint: engine.endpoint.clone(),
        app_key,
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_channel_doc_loop(ctx, CHANNEL_DOC_CADENCE, |result| match result {
            Ok(o) => {
                // Quiet once every channel is served and unchanged — the steady state,
                // which happens every four minutes and is not news.
                if o.copied > 0 || o.failed > 0 || o.unpublished > 0 {
                    log::info!(
                        "curator channel docs: copied {} unchanged {} advertised {} unpublished {} failed {}",
                        o.copied, o.unchanged, o.advertised, o.unpublished, o.failed
                    );
                }
            }
            // Expected while the engine warms up (no settings record yet).
            Err(e) => log::warn!("curator channel docs: {e}"),
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often the live-sync loop re-checks which channels it should be watching. Slow
/// on purpose: this is the RECONCILE cadence, not the delivery one — a manifest arrives
/// as soon as the author writes it, and this only decides who to be listening to.
const CHANNEL_SYNC_CADENCE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How soon to look again while a subscribed channel still isn't being watched — an
/// author's ticket takes a moment to become resolvable after they publish it.
const CHANNEL_SYNC_RETRY: std::time::Duration = std::time::Duration::from_secs(20);

/// Start the channel live-sync loop — import each subscribed channel from its author's
/// node and write what arrives into `sub/<channelID>`.
///
/// Needs no Sia session: a pushed manifest arrives already sealed and is stored as it
/// came, so nothing here resolves anything.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_channel_sync(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.channel_sync_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::ChannelSyncContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        docs: engine.docs.api().clone(),
        app_key,
        asks: engine.asks.clone(),
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_channel_sync_loop(
            ctx,
            CHANNEL_SYNC_CADENCE,
            CHANNEL_SYNC_RETRY,
            |result| match result {
            Ok(o) => {
                // Quiet when nothing changed and nothing arrived — the steady state of a
                // subscriber whose authors are idle.
                // A channel that cannot be imported is printed every pass it stays that way:
                // a members-only channel with no key yet looks exactly like this.
                if o.imported > 0
                    || o.unavailable > 0
                    || o.pushed > 0
                    || o.failed > 0
                    || o.stale > 0
                    || o.tallies > 0
                    || o.threads > 0
                {
                    log::info!(
                        "curator channel sync: imported {} (held {}) watching {} unavailable {} failed {} pushed {} stale {} tallies {} threads {}",
                        o.imported, o.held, o.watching, o.unavailable, o.failed, o.pushed, o.stale, o.tallies, o.threads
                    );
                }
            }
            // Expected while the engine warms up (no settings record yet).
            Err(e) => log::warn!("curator channel sync: {e}"),
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// The snapshot's cadence. The doc's own change stream normally wakes it, so this covers a
/// signal that never arrived — and it is when the crawl's writes, which do not wake it,
/// reach Sia at the latest (`pin_curator` snapshot's `DEFERRED`).
const SNAPSHOT_CADENCE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// How long to let writes settle before mirroring. A channel pin fans out one write per
/// item, and each upload supersedes the last, so acting on the first would pay for a
/// snapshot per item and reclaim them all again.
const SNAPSHOT_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Start the doc-to-Sia snapshot loop — the identity's durability floor, and the one
/// artifact standing between a recovery phrase and an account.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_snapshot(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.snapshot_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::SnapshotContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        sia: sia.session(),
        app_key,
    };
    let restored = pin_curator::restore::status(&engine.author_id);
    let loop_handle =
        sia.detach(async move {
            // Mirrors the whole doc, so not before all of it is put back (`pin_curator::restore`).
            restored.all_back().await;
            pin_curator::run_snapshot_loop(ctx, SNAPSHOT_CADENCE, SNAPSHOT_SETTLE, |result| {
                match result {
                    Ok(o) => {
                        if !o.unchanged {
                            log::info!(
                                "curator snapshot: {} records mirrored, {} chunk(s) apart ({} uploaded) (published {} pruned {})",
                                o.records,
                                o.chunks,
                                o.chunks_uploaded,
                                o.published,
                                o.pruned
                            );
                        }
                    }
                    Err(e) => log::warn!("curator snapshot: {e}"),
                }
            })
            .await
        });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// Put this doc back from its Sia snapshot when it holds nothing yet (`pin_curator::restore`):
/// a fresh install, or another identity on this one. A doc already marked restored is ready
/// at once. The loops that publish current state wait for it.
///
/// Idempotent (the engine keeps one), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_restore(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.restore_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::restore::RestoreContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        app_key,
        durable: pin_curator::restore::LiveDurable {
            sia: sia.session(),
            app_key,
        },
        persistent: true,
    };
    let status = pin_curator::restore::status(&engine.author_id);
    let loop_handle =
        sia.detach(async move { pin_curator::restore::run_restore(ctx, status, now_iso).await });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often this instance re-registers its dial coordinates. Well under
/// `INSTANCE_TTL_SECS`, so a missed pass doesn't drop a running instance out of the
/// identity's published endpoints.
const INSTANCE_CADENCE: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// How soon to re-register while this instance still has no address to publish, so a
/// fresh start becomes dialable in seconds rather than at the next settled pass.
const INSTANCE_RETRY: std::time::Duration = std::time::Duration::from_secs(15);

/// Start this instance's registration loop — a heartbeat saying "this node id is a
/// live endpoint for this identity", so whoever publishes the identity's coordinates
/// publishes the whole set rather than only its own.
///
/// Marks itself `durable`: the desktop is the always-on one, which is the property a
/// peer choosing among endpoints cares about.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_instance(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.instance_started() {
        return Ok(());
    }
    let ctx = pin_curator::InstanceContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        node_id: engine.node_id.clone(),
        durable: true,
    };
    // The home relay, read per pass off the diagnostics the Curator task already polls
    // the endpoint into. Per pass rather than captured, because an endpoint reaches its
    // relay some time after it binds — the first pass usually finds nothing here.
    let diag = curator.0.lock().unwrap().diag.clone();
    let relay = move || {
        diag.as_ref()
            .and_then(|d| d.lock().ok()?.relays.first().cloned())
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_instance_loop(
            ctx,
            INSTANCE_CADENCE,
            INSTANCE_RETRY,
            now_secs,
            relay,
            |result| match result {
                Ok(o) => {
                    if o.pruned > 0 {
                        log::info!("curator instance: {} live, {} pruned", o.live, o.pruned);
                    }
                }
                Err(e) => log::warn!("curator instance: {e}"),
            },
        )
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often this instance refreshes its rendezvous entry once it has a peer. Well under
/// `ENTRY_TTL_SECS`, and it also re-mints the ticket — the first one a fresh node makes
/// carries no relay address at all, so re-minting is what makes it dialable.
const RENDEZVOUS_CADENCE: std::time::Duration = std::time::Duration::from_secs(4 * 60);
/// How often to look again while a sooner pass could change something — this instance not
/// yet findable or dialable, or a live peer not yet reached — so a device that comes
/// online seconds after this one isn't waited out for the full cadence.
const RENDEZVOUS_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

/// Start the instance rendezvous loop — advertise where this desktop can be reached, and
/// sync with the identity's other instances.
///
/// Marks itself `durable`, the same way the registration loop does: a peer picking among
/// its own endpoints should reach for the one that stays up.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_rendezvous(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.rendezvous_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::RendezvousContext {
        doc: engine.doc.clone(),
        endpoint: engine.endpoint.clone(),
        app_key,
        instance_id: engine.node_id.clone(),
        durable: true,
    };
    let loop_handle = sia.detach(async move {
        pin_curator::run_rendezvous_loop(
            ctx,
            RENDEZVOUS_CADENCE,
            RENDEZVOUS_RETRY,
            now_secs,
            |result| match result {
                Ok(o) => {
                    // Quiet in the steady state: advertised, peers reached, nothing new.
                    if o.reached > 0 || o.unreachable > 0 || !o.advertised || !o.dialable {
                        log::info!(
                            "curator rendezvous: advertised {} dialable {} peers {} reached {} syncing {} unreachable {}",
                            o.advertised, o.dialable, o.peers, o.reached, o.syncing, o.unreachable
                        );
                    }
                }
                Err(e) => log::warn!("curator rendezvous: {e}"),
            },
        )
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often the engagement crawl runs.
///
/// Slower than the loops that keep this identity reachable, because it is reading OTHER
/// people's directories: every pass costs a DHT resolve and a Sia download per actor in the
/// graph, and a count being a few minutes behind is not a problem the way an expired
/// locator is. It doubles as the retention check, which is the other reason it repeats at
/// all rather than running once.
const ENGAGEMENT_CADENCE: std::time::Duration = std::time::Duration::from_secs(30);
/// How many passes between crawls, so the expensive half still runs every ~10 minutes.
///
/// Folding is local and costs nothing, so it runs at the cadence above; reading everybody
/// else's directories is a DHT resolve and possibly a Sia download each, and a count being
/// a few minutes behind is not the problem an expired locator is.
const ENGAGEMENT_CRAWL_EVERY: u32 = 20;

/// Start the engagement loop — read what the graph has endorsed, hold what verifies, and
/// publish a tally per subject into the channel that owns it.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_engagement(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    // This identity's own did:dht, so the loop can include its own endorsements without
    // resolving itself over the network — a published copy lags local edits, and an author
    // is pin #1 on their own post, so leaving them out would make a fresh post read zero.
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    // The knocks this instance has been sent. Engagement drains them, because turning one
    // into a count needs the subject table this pass builds anyway.
    let inbox = curator
        .0
        .lock()
        .unwrap()
        .inbox_slot
        .lock()
        .unwrap()
        .clone()
        .ok_or("curator inbox is not up yet")?;
    let ctx = pin_curator::EngagementContext {
        net: crawl_network(&curator, &engine, sia.session()),
        // Everything held, which is what this means until there is somewhere to review a
        // comment held back.
        comment_policy: Default::default(),
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        docs: engine.docs.api().clone(),
        sia: sia.session(),
        app_key,
        inbox,
        instance_id: engine.node_id.clone(),
        fold_lock: Default::default(),
        pointer_checks: Default::default(),
        floor_lock: Default::default(),
        asks: engine.asks.clone(),
    };
    // Marked started only once everything the loop needs is in hand. Setting it up front
    // makes a TRANSIENT failure permanent: the command returns an error the caller
    // swallows, and every retry then short-circuits on a flag set by an attempt that never
    // ran. A second caller that races this does its setup twice and one of them returns —
    // wasteful for an instant, where the other way round is a loop that never starts.
    if engine.engagement_started() {
        return Ok(());
    }
    let restored = pin_curator::restore::status(&engine.author_id);
    let loop_handle = sia.detach(async move {
        // Publishes current state, so not before the doc is put back (`pin_curator::restore`).
        restored.core_back().await;
        pin_curator::run_engagement_loop(
            ctx,
            own_did,
            ENGAGEMENT_CADENCE,
            ENGAGEMENT_CRAWL_EVERY,
            now_iso,
            |result| {
            match result {
                Ok(o) => {
                    // Quiet when a pass found nothing new. Reported when anything moved, or
                    // when something was unreachable or rejected — both of which say
                    // something about the count's honesty.
                    // Any knock at all is reported, whatever became of it. A knock was
                    // aimed at us on purpose, so one that arrives and is discarded is the
                    // most interesting thing a pass can do — and the quietest.
                    let knocks = o.knocks_refused
                        + o.knocked
                        + o.knocks_rejected
                        + o.knocks_not_ours
                        + o.stale_knocks;
                    // Withdrawals likewise, and for the same reason: one arriving is the
                    // only way an out-of-graph count ever comes down.
                    let withdrawals = o.retractions_applied
                        + o.retractions_rejected
                        + o.retractions_not_ours
                        + o.retractions_ignored;
                    // The comment lane reports in its own sections, and only when it moved.
                    // Its counts were computed and never printed, which left a run unable to
                    // say whether this identity holds a conversation at all — the gesture
                    // numbers never answer that, so a comment arriving and a comment never
                    // having been written read the same in the log.
                    let c = &o.comments;
                    let comments = c.taken
                        + c.rejected
                        + c.not_ours
                        + c.stale
                        + c.unreachable
                        + c.published
                        + c.published_floor
                        + c.floor_failed
                        + c.dropped
                        + c.withheld;
                    let comment_withdrawals = c.retracted
                        + c.withdrawn
                        + c.retractions_rejected
                        + c.retractions_not_ours
                        + c.retractions_ignored;
                    let comment_section = if comments > 0 {
                        format!(
                            " | comments: taken {} rejected {} not-ours {} stale {} unreachable {} published {} floor {} floor-failed {} dropped {} withheld {}",
                            c.taken, c.rejected, c.not_ours, c.stale, c.unreachable,
                            c.published, c.published_floor, c.floor_failed, c.dropped,
                            c.withheld
                        )
                    } else {
                        String::new()
                    };
                    let comment_withdrawal_section = if comment_withdrawals > 0 {
                        format!(
                            " | comment withdrawals: retracted {} withdrawn {} rejected {} not-ours {} ignored {}",
                            c.retracted, c.withdrawn, c.retractions_rejected,
                            c.retractions_not_ours, c.retractions_ignored
                        )
                    } else {
                        String::new()
                    };
                    // Each knock turned away, by what it was: a rejection leaves no other trace,
                    // since nothing is sent back and the sender never sends it again.
                    for line in &o.turned_away {
                        log::warn!("curator knock turned away: {line}");
                    }
                    // Each member-tree pointer signed this pass, and whether it read back.
                    for line in &o.members_pointed {
                        log::info!("curator members: {line}");
                    }
                    // Only when one was taken in or let go: a scan that found its channels
                    // unchanged is the steady state.
                    if o.mentions.held > 0 || o.mentions.released > 0 {
                        log::info!(
                            "curator mentions: held {} released {} scanned {} unchanged {}",
                            o.mentions.held,
                            o.mentions.released,
                            o.mentions.scanned,
                            o.mentions.skipped
                        );
                    }
                    // From somebody blocked, in every lane: proof in the log that a block holds.
                    let held_back = o.held_back + c.held_back + o.mentions.held_back;
                    if o.added > 0
                        || o.owed > 0
                        || o.owed_left > 0
                        || o.withdrawn > 0
                        || held_back > 0
                        || o.unreachable > 0
                        || o.rejected > 0
                        || knocks > 0
                        || withdrawals > 0
                        || o.published > 0
                        || o.publish_failed > 0
                        || o.members_published > 0
                        || o.members_failed > 0
                        || o.invitations > 0
                        || o.requests > 0
                        || o.denials > 0
                        || o.members_left > 0
                        || o.moved > 0
                        || comments > 0
                        || comment_withdrawals > 0
                        || !o.problems.is_empty()
                    {
                        // What took the knocks says so, apart from a pass: the two now run
                        // separately, and which one did the work is half of reading the line.
                        let what = if o.floor_lane {
                            "floors"
                        } else if o.knocks_taken {
                            "knocks"
                        } else {
                            "engagement"
                        };
                        log::info!(
                            "curator {what}: reached {} unreachable {} added {} withdrawn {} folded {} owed {} owed-left {} floors {} tallies {} cleared {} rejected {} not-ours {} published {} publish-failed {} member-bands {} members-failed {} invitations {} requests {} denials {} left {} held-back {} | knocks: accepted {} rejected {} not-ours {} stale {} refused {} moved {} | withdrawals: applied {} rejected {} not-ours {} ignored {}{}{}",
                            o.reached, o.unreachable, o.added, o.withdrawn, o.folded, o.owed,
                            o.owed_left, o.floors, o.tallies,
                            o.cleared, o.rejected, o.not_ours, o.published,
                            o.publish_failed, o.members_published, o.members_failed,
                            o.invitations, o.requests, o.denials, o.members_left, held_back,
                            o.knocked, o.knocks_rejected,
                            o.knocks_not_ours, o.stale_knocks, o.knocks_refused, o.moved,
                            o.retractions_applied,
                            o.retractions_rejected, o.retractions_not_ours,
                            o.retractions_ignored, comment_section,
                            comment_withdrawal_section
                        );
                        if !o.problems.is_empty() {
                            log::warn!("curator {what}: {}", o.problems.join("; "));
                        }
                    }
                }
                Err(e) => log::warn!("curator engagement: {e}"),
            }
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often a discovery pass puts everybody outstanding on the resolution queue.
///
/// The pass reads nobody — the queue beside it does, as many at once as the DHT allowance
/// leaves room for — so this only decides how soon somebody the doc names but nothing asked
/// for is noticed, and how often the held network is queued to be read again.
const DISCOVER_CADENCE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// A page landing on somebody: the desktop half of pin-core's `visit_person`.
#[tauri::command]
pub async fn curator_visit_person(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
    did: String,
) -> Result<String, String> {
    read_person_command(&curator, &sia, app_key_hex, did, true).await
}

/// Read somebody for a screen that is not looking at them: the desktop half of pin-core's
/// `look_up_person`.
#[tauri::command]
pub async fn curator_look_up_person(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
    did: String,
) -> Result<String, String> {
    read_person_command(&curator, &sia, app_key_hex, did, false).await
}

async fn read_person_command(
    curator: &CuratorState,
    sia: &crate::sia::SiaState,
    app_key_hex: String,
    did: String,
    looked_at: bool,
) -> Result<String, String> {
    let engine = current_engine(curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let ctx = pin_curator::DiscoverContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        net: crawl_network(curator, &engine, sia.session()),
        app_key,
        asks: engine.asks.clone(),
    };
    let now = now_iso();
    sia.run(move |_| async move {
        let visit = if looked_at {
            pin_curator::visit_person(&ctx, &own_did, &did, &now).await
        } else {
            pin_curator::look_up_person(&ctx, &own_did, &did, &now).await
        };
        serde_json::to_string(&visit).map_err(|e| format!("encode: {e}"))
    })
    .await
}

/// A page landing on a channel: read it now through the crawl's network, record the
/// sighting, and answer with what was found, as JSON — the desktop half of pin-core's
/// `visit_channel`. Needs the engine, not the discovery loop.
#[tauri::command]
pub async fn curator_visit_channel(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
    channel_key: Vec<u8>,
    author: String,
    view: bool,
) -> Result<String, String> {
    let engine = current_engine(&curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let key: [u8; 32] = channel_key
        .as_slice()
        .try_into()
        .map_err(|_| "channel key must be 32 bytes")?;
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let ctx = pin_curator::DiscoverContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        net: crawl_network(&curator, &engine, sia.session()),
        app_key,
        asks: engine.asks.clone(),
    };
    let now = now_iso();
    sia.run(move |_| async move {
        let visit = if view {
            pin_curator::visit_channel(&ctx, &own_did, &key, &author, &now).await
        } else {
            pin_curator::read_channel_now(&ctx, &own_did, &key, &author, &now).await
        };
        serde_json::to_string(&visit).map_err(|e| format!("encode: {e}"))
    })
    .await
}

/// Start the discovery loop — read some of the identities this one knows about and has
/// never looked at, and record what they publish.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_discover(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    // This identity's own did:dht, so the crawl leaves itself off its own frontier: anyone
    // in the graph who follows one of this identity's channels names it as an edge, and
    // reading yourself over the network answers with what local state already holds.
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let ctx = pin_curator::DiscoverContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        net: crawl_network(&curator, &engine, sia.session()),
        app_key,
        asks: engine.asks.clone(),
    };
    // Marked started only once everything the loop needs is in hand, for the reason
    // `curator_start_engagement` spells out: a flag set before setup makes a transient
    // failure permanent.
    if engine.discover_started() {
        return Ok(());
    }
    // Announced once, the way every other loop announces itself, and for a reason specific
    // to this one: a pass is deliberately QUIET when it found nothing to do, so without
    // this line a settled graph and a loop that never started read identically in the log
    // — which are the two states anybody reading it is trying to tell apart. Once at
    // startup rather than per pass, so it stays a fact about this process rather than a
    // heartbeat.
    log::info!(
        "curator discover: loop started (cadence {}s; the queue reads up to {} at once and logs `curator queue:` while busy)",
        DISCOVER_CADENCE.as_secs(),
        pin_pkarr::in_flight(),
    );
    let loop_handle = sia.detach(async move {
        pin_curator::run_discover_loop(ctx, own_did, DISCOVER_CADENCE, now_iso, |result| {
            match result {
                Ok(o) => {
                    // What the pass queued; what the queue read is its own `curator queue:`
                    // line. Quiet when nothing is held and nothing is waiting to be read.
                    // `unread` is reported because a nonzero one means part of the held
                    // network was invisible to this pass, which is worth seeing if it never
                    // stops.
                    if o.held > 0 || o.frontier > 0 || o.sighted > 0 || o.cached > 0 || o.unread > 0 {
                        log::info!(
                            "curator discover: held {} frontier {} first {} refresh {} sighted {} cached {} unread {}",
                            o.held,
                            o.frontier,
                            o.first,
                            o.refresh,
                            o.sighted,
                            o.cached,
                            o.unread
                        );
                    }
                }
                Err(e) => log::warn!("curator discover: {e}"),
            }
        })
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// How often delivery looks for endorsements nobody has been told about.
///
/// The backstop, not the schedule: an endorsement being written wakes the loop, and this
/// only covers a signal that never arrived. Long, because a pass with nothing outstanding
/// is a doc scan and no network at all.
const DELIVER_CADENCE: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How soon to try again while something is still undelivered. Nothing writes an
/// endorsement a second time to say it still hasn't landed, so an unreachable author is
/// the one case with no wake behind it.
const DELIVER_RETRY: std::time::Duration = std::time::Duration::from_secs(30);
/// How long to hold after a wake. Pinning a channel writes an endorsement per item, and
/// they should cost one pass between them rather than one each.
const DELIVER_SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

/// Start the delivery loop — knock this identity's endorsements through to the people
/// they are about.
///
/// The only route by which engagement reaches an author outside this identity's graph: a
/// crawl reads the directories of people you already know, and someone who has never
/// heard of you does not read yours.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_deliver(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let endpoint = curator
        .0
        .lock()
        .unwrap()
        .endpoint_slot
        .lock()
        .unwrap()
        .clone()
        .map(|r| r.named)
        .ok_or("curator endpoint is not up yet")?;
    let ctx = pin_curator::DeliverContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        endpoint,
        app_key,
        sia: Some(sia.session()),
    };
    // After the setup, not before — see `curator_start_engagement` for why.
    if engine.deliver_started() {
        return Ok(());
    }
    let deliver_asked = engine.asks.deliver_asked();
    let loop_handle = sia.detach(async move {
        pin_curator::run_deliver_loop(
            ctx,
            deliver_asked,
            own_did,
            DELIVER_CADENCE,
            DELIVER_RETRY,
            DELIVER_SETTLE,
            now_iso,
            |result| match result {
                // Quiet when everything has already been delivered, which is the steady
                // state. Reported when something moved or is still outstanding.
                Ok(o) => {
                    // `no_target` is reported too: an endorsement with nobody to knock is
                    // the quietest possible failure — the loop is running, finding work,
                    // and doing nothing with it — so a pass that hits one has to say so.
                    if o.delivered > 0
                        || o.unreachable > 0
                        || o.dropped > 0
                        || o.no_target > 0
                        || o.retracted > 0
                        || o.retract_failed > 0
                        || o.invitations > 0
                        || o.invitations_unreachable > 0
                        || o.requests > 0
                        || o.requests_unreachable > 0
                        || o.denials > 0
                        || o.denials_unreachable > 0
                        || o.withheld > 0
                        || o.unconfirmed > 0
                        || o.mentions > 0
                        || o.mentions_unreachable > 0
                        || o.mentions_recalled > 0
                        || o.mentions_recall_failed > 0
                        || o.moved > 0
                        || o.moved_unreachable > 0
                    {
                        log::info!(
                            "curator deliver: delivered {} already {} unreachable {} no-target {} own {} | mentions: withheld {} unconfirmed {} | post mentions: pointed {} unreachable {} recalled {} recall-failed {} | withdrawn: told {} unreachable {} forgotten {} | invitations: delivered {} unreachable {} | requests: delivered {} unreachable {} | denials: delivered {} unreachable {} | moved: told {} unreachable {}",
                            o.delivered,
                            o.already,
                            o.unreachable,
                            o.no_target,
                            o.own,
                            o.withheld,
                            o.unconfirmed,
                            o.mentions,
                            o.mentions_unreachable,
                            o.mentions_recalled,
                            o.mentions_recall_failed,
                            o.retracted,
                            o.retract_failed,
                            o.dropped,
                            o.invitations,
                            o.invitations_unreachable,
                            o.requests,
                            o.requests_unreachable,
                            o.denials,
                            o.denials_unreachable,
                            o.moved,
                            o.moved_unreachable
                        );
                        let stranded: Vec<&str> = o
                            .steps
                            .iter()
                            .filter(|s| s.result == "no target")
                            .map(|s| s.rkey.as_str())
                            .collect();
                        if !stranded.is_empty() {
                            log::warn!("curator deliver: no target for {}", stranded.join(", "));
                        }
                    }
                }
                Err(e) => log::warn!("curator deliver: {e}"),
            },
        )
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// Run ONE delivery pass now and report everything it decided.
///
/// The loop's own reporting is a summary, and every interesting failure on this path is
/// silent by nature — no target, no dialable address, a dial nobody answers all leave the
/// same trace as never having tried. This runs the same `deliver_once` the loop runs and
/// hands back the per-endorsement steps, so "nothing was delivered" can be told apart from
/// "nothing needed delivering".
///
/// Diagnostic, not part of the loop: it is safe to call at any time, and it does exactly
/// what a scheduled pass does, so it cannot report on behaviour the loop doesn't have.
#[tauri::command]
pub async fn curator_deliver_probe(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<String, String> {
    let engine = current_engine(&curator)?;
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let own_did = crate::identity::did_dht(&crate::identity::derive_identity(&app_key)?);
    let endpoint = curator
        .0
        .lock()
        .unwrap()
        .endpoint_slot
        .lock()
        .unwrap()
        .clone()
        .map(|r| r.named)
        .ok_or("curator endpoint is not up yet")?;
    let ctx = pin_curator::DeliverContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        endpoint,
        app_key,
        sia: Some(sia.session()),
    };
    let outcome = sia
        .run(move |_| async move { pin_curator::deliver_once(&ctx, &own_did, &now_iso()).await })
        .await?;
    serde_json::to_string(&outcome).map_err(|e| format!("encode: {e}"))
}

/// How often the identity's coordinates are republished. Same reasoning as the locator
/// keep-alive: a pkarr record ages off Mainline in a couple of hours, and an identity
/// nobody republishes stops resolving.
const IDENTITY_CADENCE: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// How soon to republish while the packet carries nothing anyone could dial.
const IDENTITY_RETRY: std::time::Duration = std::time::Duration::from_secs(20);
/// How long to let writes settle before republishing. Creating a channel writes settings
/// and a manifest, so acting on the first would publish the packet twice.
const IDENTITY_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Start the identity-publishing loop — one packet under the did:dht key carrying the
/// directory pointer, the doc namespace, and every live endpoint.
///
/// The one writer of that record. It used to be two (this process at startup, a React
/// effect seconds later), each publishing a whole packet over the other.
///
/// Idempotent (the engine keeps one loop), so a remounting caller can just call it.
#[tauri::command]
pub async fn curator_start_identity(
    curator: tauri::State<'_, CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    app_key_hex: String,
) -> Result<(), String> {
    let engine = current_engine(&curator)?;
    if engine.identity_started() {
        return Ok(());
    }
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key hex must be 32 bytes")?;
    let ctx = pin_curator::IdentityContext {
        doc: engine.doc.clone(),
        blobs: (*engine.blobs).clone(),
        author_id: engine.author_id,
        sia: sia.session(),
        app_key,
        namespace_id: engine.namespace_id.clone(),
        asks: engine.asks.clone(),
    };
    let report = curator.report_handle();
    let restored = pin_curator::restore::status(&engine.author_id);
    let loop_handle = sia.detach(async move {
        // Publishes current state, so not before the doc is put back (`pin_curator::restore`).
        restored.core_back().await;
        pin_curator::run_identity_loop(
            ctx,
            IDENTITY_CADENCE,
            IDENTITY_RETRY,
            IDENTITY_SETTLE,
            now_iso,
            now_secs,
            move |result| {
                let note = match &result {
                    Ok(o) if o.empty => "nothing to advertise yet".to_string(),
                    Ok(o) => format!(
                        "ok ({}{}, {} of {} endpoint(s) dialable){}",
                        if o.unchanged {
                            "unchanged"
                        } else {
                            "published"
                        },
                        if o.uploaded { " + uploaded" } else { "" },
                        o.dialable,
                        o.endpoints,
                        // The one number here that means something the user wrote is not
                        // going out: a comment on a channel whose key is no longer held is
                        // left out rather than published in the clear.
                        if o.comments_unsealable > 0 {
                            format!(" — {} comment(s) unsealable", o.comments_unsealable)
                        } else {
                            String::new()
                        }
                    ),
                    Err(e) => format!("failed: {e}"),
                };
                // The note carries its own outcome, so the level follows it rather than
                // logging a failed pass as news.
                if result.is_err() {
                    log::warn!("curator identity: {note}");
                } else {
                    log::info!("curator identity: {note}");
                }
                report(note);
            },
        )
        .await
    });
    curator.0.lock().unwrap().loops.push(loop_handle);
    Ok(())
}

/// Wall-clock seconds. Passed into the shared loop rather than read inside it, because
/// `SystemTime::now()` panics on the wasm target the same crate compiles for.
fn now_iso() -> String {
    // RFC 3339 with milliseconds, matching `new Date().toISOString()` — the directory's
    // `updatedAt` is read by clients that expect that shape.
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() as i64;
    let millis = d.subsec_millis();
    let (y, mo, da, h, mi, s) = civil_from_unix(secs);
    format!("{y:04}-{mo:02}-{da:02}T{h:02}:{mi:02}:{s:02}.{millis:03}Z")
}

/// Days-from-civil, inverted (Howard Hinnant's algorithm). Cheaper than a date crate
/// for the one timestamp this process formats.
fn civil_from_unix(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
        (rem % 60) as u32,
    )
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The namespace ids of every channel doc the Curator currently holds. Empty when the
/// engine is down, rather than an error — callers treat it as "none open yet".
#[tauri::command]
pub fn docs_channel_namespaces(state: tauri::State<CuratorState>) -> Vec<String> {
    current_engine(&state)
        .map(|e| e.channel_namespaces())
        .unwrap_or_default()
}

/// Actively sync the Curator's replica with the peer(s) in `ticket` — the desktop
/// equivalent of pin-core's `start_sync` (which the in-webview wasm engine can't run
/// on desktop). The ticket only supplies WHERE to dial; the namespace is already ours
/// (same identity → same namespace). One import reconciles BOTH directions, so this is
/// what lets a desktop actively pull from a peer (its own other device, a web tab)
/// rather than only being synced-from — the piece that makes desktop and web fully
/// symmetric. Sync runs in the Curator's engine; LiveEvents aren't surfaced over IPC
/// (reconciliation doesn't need a subscriber), so the frontend's onEvent stays quiet
/// on desktop.
#[tauri::command]
pub async fn curator_start_sync(
    state: tauri::State<'_, CuratorState>,
    ticket: String,
) -> Result<(), String> {
    let engine = current_engine(&state)?;
    let ticket = DocTicket::from_str(&ticket).map_err(|e| format!("bad ticket: {e}"))?;
    engine
        .doc
        .start_sync(ticket.nodes)
        .await
        .map_err(|e| format!("start_sync: {e}"))?;
    Ok(())
}

/// Owns a dedicated tokio runtime for the Curator's lifetime and drives the
/// async endpoint loop on it.
fn run_curator(
    running: Arc<AtomicBool>,
    diag: Arc<Mutex<Diag>>,
    doc_slot: DocSlot,
    endpoint_slot: EndpointSlot,
    inbox_slot: InboxSlot,
    data_dir: Option<PathBuf>,
    creds: Option<SiaCreds>,
    relays: pin_rpc::relays::Relays,
) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let mut d = diag.lock().unwrap();
            d.phase = "error";
            d.last_error = Some(format!("tokio runtime: {e}"));
            return;
        }
    };
    rt.block_on(curator_loop(
        running,
        diag,
        doc_slot,
        endpoint_slot,
        inbox_slot,
        data_dir,
        creds,
        relays,
    ));
}

/// Load the persisted iroh secret key, or generate one and persist it. The key
/// IS the node's network identity (its EndpointId / dial-by-key address), so it
/// must be stable across restarts. Returns the key and whether it's durable
/// (false = we couldn't read or write the file and are running ephemerally).
fn load_or_create_key(path: Option<&Path>) -> (SecretKey, bool) {
    let Some(path) = path else {
        return (SecretKey::generate(), false);
    };
    if let Ok(bytes) = fs::read(path) {
        if let Ok(arr) = <[u8; 32]>::try_from(bytes.as_slice()) {
            return (SecretKey::from_bytes(&arr), true);
        }
        log::warn!("curator key file malformed; regenerating");
    }
    let key = SecretKey::generate();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let persisted = fs::write(path, key.to_bytes()).is_ok();
    if !persisted {
        log::warn!("curator could not persist key at {}", path.display());
    }
    (key, persisted)
}

async fn curator_loop(
    running: Arc<AtomicBool>,
    diag: Arc<Mutex<Diag>>,
    doc_slot: DocSlot,
    endpoint_slot: EndpointSlot,
    inbox_slot: InboxSlot,
    data_dir: Option<PathBuf>,
    creds: Option<SiaCreds>,
    relays: pin_rpc::relays::Relays,
) {
    let node_key_path = data_dir.as_ref().map(|d| d.join("node_key"));

    let (secret, persisted) = load_or_create_key(node_key_path.as_deref());
    log::info!(
        "curator binding iroh endpoint (identity: {})",
        if persisted { "persisted" } else { "ephemeral" }
    );
    let endpoint = match Endpoint::builder(&relays).secret_key(secret).bind().await {
        Ok(ep) => ep,
        Err(e) => {
            log::error!("curator endpoint bind failed: {e}");
            let mut d = diag.lock().unwrap();
            d.phase = "error";
            d.last_error = Some(format!("{e}"));
            return;
        }
    };

    // Unpublished and minted fresh each start, so nothing maps it to this identity and a
    // restart is a new reader. Dial-only: no router accepts on it.
    let reader = match Endpoint::bind(&relays).await {
        Ok(ep) => ep,
        Err(e) => {
            log::error!("curator reader endpoint bind failed: {e}");
            let mut d = diag.lock().unwrap();
            d.phase = "error";
            d.last_error = Some(format!("{e}"));
            return;
        }
    };
    log::info!("curator reading as {} (unpublished)", reader.id());
    let node_id = endpoint.id().to_string();
    log::info!("curator online as {node_id}");
    {
        let mut d = diag.lock().unwrap();
        d.node_id = Some(node_id);
        d.phase = "connecting";
        d.started = Some(Instant::now());
    }

    // The persistent iroh-docs engine on the Curator's endpoint (step 3a: alongside
    // atrium, mounted on the same Router below). It doesn't depend on the atrium
    // repo, so it comes up here; held for the loop's lifetime so its redb + fs blobs
    // stores (FsStore owns its own runtime) stay open as long as the Router serves
    // them. "reopened from disk" is the persistence proof — the marker written on
    // first run survives restarts. Best-effort; needs the AppKey (the doc's identity
    // derives from it) and a data dir.
    let doc_engine: Option<Arc<DocEngine>> = match (creds.as_ref(), data_dir.as_deref()) {
        (Some(c), Some(dir)) => {
            match crate::docstore::open_or_create(&endpoint, dir, &c.app_key_hex).await {
                Ok(engine) => {
                    log::info!(
                        "curator docs engine online: ns={} ({})",
                        engine.namespace_id,
                        if engine.reopened {
                            "reopened from disk"
                        } else {
                            "created fresh"
                        }
                    );
                    Some(Arc::new(engine))
                }
                Err(e) => {
                    log::warn!("curator docs engine failed: {e}");
                    None
                }
            }
        }
        _ => {
            log::info!("curator docs engine: skipped (no Sia session / data dir)");
            None
        }
    };
    // Feed the repo diagnostics from the docs engine, and publish the engine handle
    // so the `docs_*` IPC commands serve the frontend against this same replica.
    if let Some(engine) = doc_engine.as_ref() {
        let mut d = diag.lock().unwrap();
        d.docs_namespace = Some(engine.namespace_id.clone());
        d.docs_reopened = engine.reopened;
    }
    *doc_slot.lock().unwrap() = doc_engine.clone();
    *endpoint_slot.lock().unwrap() = Some(pin_curator::ReadEndpoints {
        anyone: reader.clone(),
        named: endpoint.clone(),
    });

    // Serve the /hey inbox over iroh, plus the iroh-docs / blobs / gossip protocols
    // when the docs engine is up — one ALPN-multiplexed Router. The atrium repo and
    // its head/record/diff verbs are gone; iroh-docs' own sync subsumes them.
    let inbox = crate::rpc::new_inbox();
    // Published immediately rather than after the self-test below: the frontend starts
    // its loops as soon as the doc slot is set, and a loop that asks for the inbox in that
    // window would find nothing and never be started again.
    *inbox_slot.lock().unwrap() = Some(inbox.clone());
    // `get` is served only with a repo to answer from: what may be served is derived from
    // this identity's settings, so without the doc every request would be refused anyway.
    let mut hey = crate::rpc::HeyHandler::new(inbox.clone());
    let app_key = creds
        .as_ref()
        .and_then(|c| pin_derive::decode_app_key(&c.app_key_hex));
    if let (Some(engine), Some(app_key)) = (doc_engine.as_ref(), app_key) {
        let (service, requests) = crate::rpc::new_get_queue();
        hey = hey.with_get(service);
        let ctx = pin_curator::ServeContext {
            doc: engine.doc.clone(),
            blobs: (*engine.blobs).clone(),
            author_id: engine.author_id,
            app_key,
        };
        tokio::spawn(pin_curator::run_serve_loop(ctx, requests));
    }
    let mut rb = iroh::protocol::Router::builder(endpoint.clone()).accept(crate::rpc::ALPN, hey);
    if let Some(engine) = doc_engine.as_ref() {
        rb = rb
            .accept(
                iroh_blobs::ALPN,
                iroh_blobs::BlobsProtocol::new(&engine.blobs, None),
            )
            .accept(iroh_gossip::ALPN, engine.gossip.clone())
            .accept(iroh_docs::ALPN, engine.docs.clone());
    }
    let r = rb.spawn();
    diag.lock().unwrap().rpc_serving = true;
    log::info!("curator serving (alpn pin-keeper/0: /hey, and get with a repo; iroh-docs when up)");

    // One-shot self-test: a throwaway client dials us and sends a /hey knock. It
    // withdraws its own synthetic frame afterwards — see `pin_rpc::remove`, and note the
    // inbox is NOT emptied: this router has been accepting since it spawned, so anything
    // else parked by now came from outside and was acknowledged.
    match crate::rpc::self_test(endpoint.addr(), &inbox, &relays).await {
        Ok(msg) => {
            log::info!("curator hey self-test: {msg}");
            diag.lock().unwrap().rpc_selftest = Some(msg);
        }
        Err(e) => {
            log::warn!("curator hey self-test failed: {e}");
            diag.lock().unwrap().rpc_selftest = Some(format!("failed: {e}"));
        }
    }
    // Held past here for the poll loop (inbox depth) and shutdown (router).
    let hey_inbox = Some(inbox);
    let router = Some(r);

    // The Curator's did:dht identity (ed25519, derived from the AppKey), for the
    // diagnostics panel.
    let identity = creds
        .as_ref()
        .and_then(|c| pin_derive::decode_app_key(&c.app_key_hex))
        .and_then(|k| match crate::identity::derive_identity(&k) {
            Ok(kp) => Some(kp),
            Err(e) => {
                log::warn!("curator identity derive failed: {e}");
                None
            }
        });
    if let Some(kp) = &identity {
        // Just the DID for diagnostics. PUBLISHING it is the identity loop's job now
        // (pin_curator::run_identity_loop): it goes out on a cadence rather than once
        // at startup, and it carries `_dir` and every live endpoint alongside `_ns` —
        // one packet from one writer, assembled from the doc.
        diag.lock().unwrap().did_dht = Some(crate::identity::did_dht(kp));
    }

    // Poll the endpoint's address set so relay connection + discovered direct
    // addresses (LAN, then public via STUN) surface as they come up.
    let mut ticket_logged = false;
    while running.load(Ordering::SeqCst) {
        let addr = endpoint.addr();
        let mut relays = Vec::new();
        let mut direct = Vec::new();
        let mut other = Vec::new();
        for a in &addr.addrs {
            // Matched rather than Debug-formatted, because the relay URL is no longer
            // only a diagnostic: the instance loop registers it as this instance's dial
            // coordinate, and `Relay(https://…)` is not an address anyone can dial.
            match a {
                TransportAddr::Relay(url) => relays.push(url.to_string()),
                TransportAddr::Ip(ip) => direct.push(ip.to_string()),
                // Non-exhaustive upstream, and a transport we have no reading of is
                // still worth surfacing as one that exists.
                other_addr => other.push(format!("{other_addr:?}")),
            }
        }
        let online = !relays.is_empty();
        let hey_queued = hey_inbox
            .as_ref()
            .map(|i| crate::rpc::queued(i) as u64)
            .unwrap_or(0);
        {
            let mut d = diag.lock().unwrap();
            d.online = online;
            d.relays = relays;
            d.direct_addrs = direct;
            d.other_addrs = other;
            d.hey_queued = hey_queued;
            d.phase = if online { "online" } else { "connecting" };
        }

        // Refresh the shareable DocTicket so a browser peer can import + sync the
        // Curator's replica. Recomputed each poll so late-discovered direct addrs land
        // in it. Built by `doc_ticket` rather than `Doc::share`, which restarts sync with
        // every peer iroh-docs remembers for the doc on every call; see
        // `pin_curator::ticket`. A browser reaches us relay-first regardless.
        if let Some(engine) = doc_engine.as_ref() {
            match pin_curator::doc_ticket(&engine.doc, engine.capability.clone(), &engine.endpoint)
                .await
            {
                Ok(ticket) => {
                    let ticket = ticket.to_string();
                    if !ticket_logged {
                        log::info!("curator doc ticket ready ({} chars)", ticket.len());
                        ticket_logged = true;
                    }
                    diag.lock().unwrap().doc_ticket = Some(ticket);
                }
                Err(e) => log::warn!("curator doc ticket: {e}"),
            }
        }

        // ~2s between polls, in short slices so stop is honored promptly.
        for _ in 0..8 {
            if !running.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    {
        let mut d = diag.lock().unwrap();
        d.phase = "stopping";
    }
    // Doc goes unavailable to the `docs_*` commands the moment teardown begins.
    *doc_slot.lock().unwrap() = None;
    *endpoint_slot.lock().unwrap() = None;
    *inbox_slot.lock().unwrap() = None;
    if let Some(r) = router {
        r.shutdown().await.ok();
    }
    endpoint.close().await;
    reader.close().await;
    log::info!("curator stopped");
    {
        let mut d = diag.lock().unwrap();
        *d = Diag::off();
    }
}

/// How far this process's uploads have got (`pin_curator::UploadProgress`), shared by the
/// pending loop and the command that reads it.
#[derive(Default)]
pub struct ProgressState(pub std::sync::Arc<pin_curator::UploadProgress>);

/// How far each upload this device is running has got, as JSON `{"<command id>": [sent,
/// expected]}`. `expected` is an estimate and `sent` can pass it.
#[tauri::command]
pub fn curator_pending_progress(progress: tauri::State<'_, ProgressState>) -> String {
    progress.0.json()
}
