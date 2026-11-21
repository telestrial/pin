// pin-core — the shared iroh-docs engine, the atproto repo's replacement.
//
// The record CRUD surface (open / put_record / get_record / delete_record /
// list_records, keyed by `collection/rkey`) is the one interface the app talks to
// in both environments: over wasm-bindgen in the browser (this file's exports) and
// over Tauri IPC to the native Curator (B2). Record values are opaque bytes — the
// same encrypted blob the app writes to atproto today — so migrating a collection
// is "write the same ciphertext into a doc entry instead of a PDS record."
//
// B1 scope: in-memory store (`MemStore`) everywhere, wasm-focused. Browser state is
// ephemeral for now (persistence across reload is a later slice). The native
// FsStore path returns in B2 when src-tauri adopts this crate for the Curator.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;

use futures_lite::StreamExt as _;
use iroh::{protocol::Router, Endpoint};
use iroh_blobs::{store::mem::MemStore, BlobsProtocol, ALPN as BLOBS_ALPN};
use iroh_docs::{
    api::Doc, engine::LiveEvent, protocol::Docs, store::Query, Author, AuthorId, Capability,
    DocTicket, NamespaceSecret, ALPN as DOCS_ALPN,
};
use iroh_gossip::{net::Gossip, ALPN as GOSSIP_ALPN};
// Shared with the native Curator: same domain-separated derivation so a browser and a
// desktop signed in with the same Sia recovery phrase land on the same namespace +
// author (the one-root-secret move).
use pin_derive::{
    collection_prefix, decode_app_key, decode_hex32, hkdf32, parse_record_key, record_key,
    RecordKey, AUTHOR_INFO, EV_CONTENT_READY, EV_ERROR, EV_INSERT_LOCAL, EV_INSERT_REMOTE,
    EV_NEIGHBOR_DOWN, EV_NEIGHBOR_UP, EV_PENDING_CONTENT_READY, EV_SYNC_FINISHED, NS_INFO,
};
// The /hey inbox knock, the same crate the native Curator serves — one protocol, so
// a peer knocking gets the same answer from a tab as from a desktop.
use pin_rpc::{HeyHandler, HeyInbox, ALPN as HEY_ALPN};
use wasm_bindgen::prelude::*;

// The live engine. Single-threaded on wasm, so a thread_local is the app singleton.
// Held as Rc so calls clone it out (cheap) and never hold the RefCell borrow across
// an await.
struct Engine {
    doc: Doc,
    /// Write capability for `doc`, which its tickets grant.
    capability: Capability,
    /// How a gesture asks the identity and deliver loops to run now; the loops started on
    /// this engine wait on the same.
    asks: pin_curator::Asks,
    /// The AppKey this engine was opened with. The Curator acts AS this identity, so it
    /// holds the credential rather than being handed it by each client call.
    app_key: [u8; 32],
    /// Channel docs, keyed by namespace id — one replica per channel this instance
    /// serves (as author) or follows (as subscriber). Separate docs rather than
    /// entries in `doc` because iroh-docs' read capability is whole-namespace: a
    /// subscriber given access to the identity doc would see every other channel's
    /// keys (leaking obscure channels' existence) and the settings ciphertext.
    /// One doc per channel is the only grain that matches Pin's per-channel `K`.
    channels: RefCell<HashMap<String, Doc>>,
    blobs: MemStore,
    author_id: AuthorId,
    endpoint: Endpoint,
    /// What reads go out under: `endpoint` as `named`, and an unpublished endpoint as
    /// `anyone` — minted fresh each `open` and dial-only, so nothing maps it to this identity.
    readers: pin_curator::ReadEndpoints,
    /// Inbound /hey knocks, parked until a reconcile loop drains them. Held so
    /// `status()` can report the depth — the same field the native Curator reports.
    hey_inbox: HeyInbox,
    /// Whether the doc-change pump is already running (see `subscribe_doc_changes`).
    /// One pump per engine: a second would double every change, and the callers most
    /// likely to subscribe twice are the ones that mount twice (StrictMode, hot reload).
    changes_subscribed: Cell<bool>,
    /// Whether the pull loop is already running (see `start_pull_loop`). One per
    /// engine — a second would double every pass's network work for nothing.
    pull_running: Cell<bool>,
    /// Same, for the locator keep-alive loop.
    keep_alive_running: Cell<bool>,
    repack_running: Cell<bool>,
    /// Same, for the pending-command loop.
    pending_running: Cell<bool>,
    /// Same, for the instance-registration loop.
    instance_running: Cell<bool>,
    /// Same, for the identity-publishing loop.
    identity_running: Cell<bool>,
    /// Channel-doc serve loop guard (see `start_channel_doc_loop`).
    channel_doc_running: Cell<bool>,
    /// Channel live-sync loop guard (see `start_channel_sync_loop`).
    channel_sync_running: Cell<bool>,
    /// Doc-to-Sia snapshot loop guard (see `start_snapshot_loop`).
    snapshot_running: Cell<bool>,
    /// Instance rendezvous loop guard (see `start_rendezvous_loop`).
    rendezvous_running: Cell<bool>,
    /// Same, for the engagement crawl/fold loop.
    engagement_running: Cell<bool>,
    discover_running: Cell<bool>,
    deliver_running: Cell<bool>,
    _gossip: Gossip,
    docs: Docs,
    _router: Router,
}

thread_local! {
    static ENGINE: RefCell<Option<Rc<Engine>>> = const { RefCell::new(None) };
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    // Ours at info, everything else at warn — the desktop log's filter — so a warning the
    // shared crates raise reaches a tab's console exactly as it reaches the desktop's file.
    if log::set_logger(&CONSOLE).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    // After the logger, which decides what of iroh's `tracing` reaches the console.
    pin_rpc::trace_log::install();
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(s: &str);
    #[wasm_bindgen(js_namespace = console, js_name = warn)]
    fn console_warn(s: &str);
    #[wasm_bindgen(js_namespace = console, js_name = info)]
    fn console_info(s: &str);
}

/// `log` into the browser console. Inert natively, where the desktop installs its own.
struct Console;

static CONSOLE: Console = Console;

impl log::Log for Console {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
            || (metadata.level() <= log::Level::Info && metadata.target().starts_with("pin_"))
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("{}", record.args());
        match record.level() {
            log::Level::Error => console_error(&line),
            log::Level::Warn => console_warn(&line),
            _ => console_info(&line),
        }
    }

    fn flush(&self) {}
}

fn je<E: std::fmt::Display>(e: E) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn engine() -> Result<Rc<Engine>, JsValue> {
    ENGINE
        .with(|e| e.borrow().clone())
        .ok_or_else(|| JsValue::from_str("pin-core not initialized (call open first)"))
}

// The relays this tab reaches the network through, once something has chosen them.
//
// Held here rather than passed to each entry point because two callers handing the
// same setting in separately is how they come to hand in different ones — and both
// legs are wanted: `pin_pkarr` fans our own records across the pkarr set, and the
// endpoint below binds against the iroh set.
thread_local! {
    static RELAYS: RefCell<Option<pin_rpc::relays::Relays>> = const { RefCell::new(None) };
}

/// Choose the relays before anything that reaches the network is built.
///
/// Sets `pin_pkarr`'s fan-out as a side effect, so the two legs cannot be configured
/// out of step with one another.
#[wasm_bindgen]
pub fn configure_relays(pkarr: Vec<String>, iroh: Vec<String>) -> Result<(), JsValue> {
    let relays = pin_rpc::relays::Relays::parse(&pkarr, &iroh).map_err(je)?;
    pin_pkarr::set_relays(relays.pkarr().to_vec());
    RELAYS.with(|r| *r.borrow_mut() = Some(relays));
    Ok(())
}

/// Open (create) the in-memory doc engine, with the namespace + author derived from
/// the Sia AppKey. Returns the namespace id. A second call rebuilds from scratch.
///
/// Refuses to bind until `configure_relays` has run. An endpoint built on a compiled-in
/// default would reach the network and work, against relays nobody picked, which is the
/// failure that takes longest to notice.
#[wasm_bindgen]
pub async fn open(app_key_hex: String) -> Result<String, JsValue> {
    let relays = RELAYS
        .with(|r| r.borrow().clone())
        .ok_or_else(|| JsValue::from_str("relays not configured (call configure_relays first)"))?;
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ns_seed = hkdf32(&app_key, NS_INFO);
    let author_seed = hkdf32(&app_key, AUTHOR_INFO);

    let endpoint = Endpoint::bind(&relays).await.map_err(je)?;
    let reader = Endpoint::bind(&relays).await.map_err(je)?;
    let readers = pin_curator::ReadEndpoints {
        anyone: reader,
        named: endpoint.clone(),
    };
    let blobs = MemStore::default();
    let gossip = Gossip::builder().spawn(endpoint.clone());
    let docs = Docs::memory()
        .spawn(endpoint.clone(), (*blobs).clone(), gossip.clone())
        .await
        .map_err(je)?;
    // Serve the /hey inbox alongside docs/blobs/gossip on one ALPN-multiplexed
    // Router — the same set the native Curator serves. A browser tab has no
    // listening socket, so inbound arrives over its relay rather than a direct
    // path, but it answers the identical protocol.
    let hey_inbox = pin_rpc::new_inbox();
    // `get` answers peers from what this tab published. The loop is started below, once the
    // doc it reads is open; a request arriving before then waits in the queue.
    let (get_service, get_requests) = pin_rpc::new_get_queue();
    let router = Router::builder(endpoint.clone())
        .accept(BLOBS_ALPN, BlobsProtocol::new(&blobs, None))
        .accept(GOSSIP_ALPN, gossip.clone())
        .accept(DOCS_ALPN, docs.clone())
        .accept(
            HEY_ALPN,
            HeyHandler::new(hey_inbox.clone()).with_get(get_service),
        )
        .spawn();

    let author = Author::from_bytes(&author_seed);
    let author_id = author.id();
    docs.api().author_import(author).await.map_err(je)?;
    let ns = NamespaceSecret::from_bytes(&ns_seed);
    let namespace_id = ns.id().to_string();
    let capability = Capability::Write(ns);
    let doc = docs
        .api()
        .import_namespace(capability.clone())
        .await
        .map_err(je)?;

    let eng = Rc::new(Engine {
        doc,
        capability,
        channels: RefCell::new(HashMap::new()),
        blobs,
        author_id,
        endpoint,
        readers,
        hey_inbox,
        changes_subscribed: Cell::new(false),
        pull_running: Cell::new(false),
        keep_alive_running: Cell::new(false),
        repack_running: Cell::new(false),
        pending_running: Cell::new(false),
        instance_running: Cell::new(false),
        identity_running: Cell::new(false),
        channel_doc_running: Cell::new(false),
        channel_sync_running: Cell::new(false),
        snapshot_running: Cell::new(false),
        rendezvous_running: Cell::new(false),
        engagement_running: Cell::new(false),
        discover_running: Cell::new(false),
        deliver_running: Cell::new(false),
        asks: pin_curator::Asks::default(),
        app_key,
        _gossip: gossip,
        docs,
        _router: router,
    });
    // Ends when this engine's router is dropped by a rebuild, which closes the queue.
    let serve = pin_curator::ServeContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key,
    };
    wasm_bindgen_futures::spawn_local(pin_curator::run_serve_loop(serve, get_requests));
    ENGINE.with(|e| *e.borrow_mut() = Some(eng));
    Ok(namespace_id)
}

/// The gesture command's context, from the open engine.
fn gesture_ctx(app_key_hex: &str) -> Result<pin_curator::GestureContext, JsValue> {
    let eng = engine()?;
    let app_key = decode_app_key(app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 32 bytes of hex"))?;
    Ok(pin_curator::GestureContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key,
        asks: eng.asks.clone(),
    })
}

/// Make a gesture — like, pin, repost — on the item the frontend names, and ask delivery
/// and the directory to run now. Answers whether a record was written.
#[wasm_bindgen]
pub async fn endorse_gesture(
    app_key_hex: String,
    kind: String,
    item_json: String,
    reference: Option<String>,
    now: String,
) -> Result<bool, JsValue> {
    let ctx = gesture_ctx(&app_key_hex)?;
    let (target, version) = pin_curator::item_from_json(&item_json).map_err(je)?;
    pin_curator::endorse(&ctx, &kind, &target, &version, reference.as_deref(), &now)
        .await
        .map_err(|e| {
            log::warn!("curator gesture: {kind}: {e}");
            je(e)
        })
}

/// Withdraw a gesture, and ask delivery and the directory to run now.
#[wasm_bindgen]
pub async fn withdraw_gesture(
    app_key_hex: String,
    kind: String,
    item_json: String,
) -> Result<(), JsValue> {
    let ctx = gesture_ctx(&app_key_hex)?;
    let (target, _) = pin_curator::item_from_json(&item_json).map_err(je)?;
    pin_curator::withdraw(&ctx, &kind, &target)
        .await
        .map_err(|e| {
            log::warn!("curator gesture: withdraw {kind}: {e}");
            je(e)
        })
}

/// Ask the deliver, identity and engagement loops to run now — after an own act's record was
/// deleted some way other than through its command, as the web's withdrawal ledger retries
/// one.
#[wasm_bindgen]
pub fn ask_after_own_act() -> Result<(), JsValue> {
    let eng = engine()?;
    eng.asks.deliver();
    eng.asks.publish_directory();
    eng.asks.engage();
    Ok(())
}

/// Write a comment the frontend drafted — its marks and its record — and ask delivery and
/// the directory to run now. Answers its id.
#[wasm_bindgen]
pub async fn comment_command(
    app_key_hex: String,
    draft_json: String,
    now: String,
) -> Result<String, JsValue> {
    let ctx = gesture_ctx(&app_key_hex)?;
    let draft = pin_curator::comment_draft_from_json(&draft_json).map_err(je)?;
    pin_curator::comment(&ctx, &draft, &now).await.map_err(|e| {
        log::warn!("curator comment: {e}");
        je(e)
    })
}

/// Take a comment back, and ask delivery and the directory to run now.
#[wasm_bindgen]
pub async fn withdraw_comment_command(
    app_key_hex: String,
    item_json: String,
    comment_id: String,
) -> Result<(), JsValue> {
    let ctx = gesture_ctx(&app_key_hex)?;
    let (target, _) = pin_curator::item_from_json(&item_json).map_err(je)?;
    pin_curator::withdraw_comment(&ctx, &target, &comment_id)
        .await
        .map_err(|e| {
            log::warn!("curator comment: withdraw: {e}");
            je(e)
        })
}

/// The open engine's context, acting as the identity it was opened with.
fn engine_ctx() -> Result<pin_curator::GestureContext, JsValue> {
    let eng = engine()?;
    Ok(pin_curator::GestureContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key: eng.app_key,
        asks: eng.asks.clone(),
    })
}

fn now_iso() -> String {
    js_sys::Date::new_0().to_iso_string().into()
}

/// Run a command from the Curator's API (`pin_curator::api`). The answer is the API's JSON,
/// errors included; this rejects only when there is no engine to ask.
#[wasm_bindgen]
pub async fn curator_call(request: String) -> Result<String, JsValue> {
    let ctx = engine_ctx()?;
    #[cfg(target_arch = "wasm32")]
    {
        let staging = staging().await;
        let uploads = UPLOADS.with(Rc::clone);
        let here = pin_curator::api::Here {
            staging: Some(&staging),
            uploads: Some(&uploads),
        };
        Ok(pin_curator::api::call_here(&ctx, here, &request, &now_iso()).await)
    }
    #[cfg(not(target_arch = "wasm32"))]
    Ok(pin_curator::api::call(&ctx, &request, &now_iso()).await)
}

// -- staged files --------------------------------------------------------------
//
// Picked bytes the page hands the Curator in pieces, kept in the origin's private file
// system — or in memory where that cannot be trusted, which `durable` says — until their
// upload lands. The store and its rules are `pin_curator::staging`.

#[cfg(target_arch = "wasm32")]
thread_local! {
    static STAGING: Rc<async_lock::OnceCell<Arc<pin_curator::staging::Staging>>> =
        Rc::new(async_lock::OnceCell::new());
}

/// This tab's store, opened on first use.
#[cfg(target_arch = "wasm32")]
async fn staging() -> Arc<pin_curator::staging::Staging> {
    let cell = STAGING.with(Rc::clone);
    cell.get_or_init(|| async { Arc::new(pin_curator::staging::Staging::web().await) })
        .await
        .clone()
}

/// Start a staged file. Answers `{stagedID, durable}` as JSON.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn stage_begin() -> Result<String, JsValue> {
    let begun = staging().await.begin().await.map_err(je)?;
    serde_json::to_string(&begun).map_err(je)
}

/// Add the next piece of a staged file. Answers how much has been written in all.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn stage_append(staged_id: String, bytes: Vec<u8>) -> Result<f64, JsValue> {
    let written = staging()
        .await
        .append(&staged_id, &bytes)
        .await
        .map_err(je)?;
    Ok(written as f64)
}

/// Finish a staged file. Answers its size.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn stage_end(staged_id: String) -> Result<f64, JsValue> {
    let size = staging().await.end(&staged_id).await.map_err(je)?;
    Ok(size as f64)
}

/// Let go of a staged file nothing will upload: a draft given up before its upload began.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn stage_discard(staged_id: String) -> Result<(), JsValue> {
    staging().await.remove(&staged_id).await.map_err(je)
}

// -- uploads --------------------------------------------------------------------
//
// A post's files uploaded before the post is made, kept here under the client's upload id
// until `publish-post` names them or the client abandons them (`pin_curator::uploads`).

#[cfg(target_arch = "wasm32")]
thread_local! {
    static UPLOADS: Rc<pin_curator::uploads::Uploads> = Rc::new(pin_curator::uploads::Uploads::new());
}

/// Upload staged files under the request's upload id: `{uploadID, files: [{stagedID,
/// mimeType, filename?}]}`. Calls `on_progress(sent, expected)` per shard sent; `expected`
/// is an estimate, and `sent` can pass it. Answers the attachments, in order, as JSON.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn upload_staged(
    request: String,
    on_progress: js_sys::Function,
) -> Result<String, JsValue> {
    let request: pin_curator::uploads::UploadRequest =
        serde_json::from_str(&request).map_err(je)?;
    let ctx = engine_ctx()?;
    let staging = staging().await;
    let mut total = 0;
    for file in &request.files {
        total += staging
            .size(&file.staged_id)
            .await
            .map_err(je)?
            .unwrap_or(0);
    }
    let expected = pin_sia::packed_upload_shards(total) as f64;
    let sent = std::cell::Cell::new(0.0);
    let on_shard: pin_sia::ShardCallback = Arc::new(move || {
        sent.set(sent.get() + 1.0);
        let _ = on_progress.call2(
            &JsValue::NULL,
            &JsValue::from_f64(sent.get()),
            &JsValue::from_f64(expected),
        );
    });
    let uploads = UPLOADS.with(Rc::clone);
    let made = uploads
        .upload(
            &pin_curator::SiaPublisher::new(&ctx, sia()),
            &staging,
            request,
            Some(on_shard),
        )
        .await
        .map_err(je)?;
    serde_json::to_string(&made).map_err(je)
}

/// Give up on an upload: what it made is deleted, now or when it lands.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn abandon_upload(upload_id: String) -> Result<(), JsValue> {
    let ctx = engine_ctx()?;
    let uploads = UPLOADS.with(Rc::clone);
    uploads
        .abandon(&pin_curator::SiaPublisher::new(&ctx, sia()), &upload_id)
        .await;
    Ok(())
}

/// Answer a read from the Curator's API.
#[wasm_bindgen]
pub async fn curator_read(request: String) -> Result<String, JsValue> {
    let ctx = engine_ctx()?;
    Ok(pin_curator::api::read(&ctx, &request).await)
}

/// The collections a read depends on, so the client can read again when one changes.
#[wasm_bindgen]
pub fn curator_read_collections(request: String) -> Result<Vec<String>, JsValue> {
    let read: pin_curator::api::Read = serde_json::from_str(&request).map_err(je)?;
    Ok(pin_curator::api::read_collections(&read)
        .into_iter()
        .map(String::from)
        .collect())
}

/// A command planned over records handed in — `pin_curator::api::plan_over`, for the
/// integration tier's map, which has no doc. `entries_json` is `[{collection, rkey, value}]`;
/// `device` and `staged` are what its stand-in staging store holds, `pending_json` the
/// pending record a cancel names, and `uploaded_json` its finished uploads as
/// `{uploadID: [attachment]}`.
#[wasm_bindgen]
pub fn api_plan_over(
    app_key_hex: String,
    request: String,
    entries_json: String,
    restored: bool,
    device: Option<String>,
    staged: Vec<String>,
    pending_json: Option<String>,
    uploaded_json: Option<String>,
    now: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 32 bytes of hex"))?;
    let entries = serde_json::from_str(&entries_json).map_err(je)?;
    let local = pin_curator::api::Local {
        device,
        staged: staged.into_iter().collect(),
        pending: pending_json.and_then(|j| serde_json::from_str(&j).ok()),
        uploaded: match uploaded_json {
            Some(j) => serde_json::from_str(&j).map_err(je)?,
            None => Default::default(),
        },
    };
    Ok(pin_curator::api::plan_over(
        &app_key, &request, entries, restored, local, &now,
    ))
}

/// A pending record marked cancelled — what a `cancel` write does, for the integration
/// tier's map. `None` when the record does not read.
#[wasm_bindgen]
pub fn pending_cancelled(record: String) -> Option<String> {
    pin_curator::pending::cancelled_record(record.as_bytes())
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// A read answered over records handed in — `pin_curator::api::read_over`.
#[wasm_bindgen]
pub fn api_read_over(
    app_key_hex: String,
    request: String,
    entries_json: String,
    restored: bool,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 32 bytes of hex"))?;
    let entries = serde_json::from_str(&entries_json).map_err(je)?;
    Ok(pin_curator::api::read_over(
        &app_key, &request, entries, restored,
    ))
}

/// What writing a comment writes, in order, and its id, as JSON —
/// `{commentID, writes: [{collection, rkey, value}]}` with each value the exact text to
/// store. The command's own plan apart from any doc, for the integration tier's map.
#[wasm_bindgen]
pub fn comment_plan(
    app_key_hex: String,
    draft_json: String,
    now: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 32 bytes of hex"))?;
    let draft = pin_curator::comment_draft_from_json(&draft_json).map_err(je)?;
    let (id, writes) = pin_curator::comment_writes(&app_key, &draft, &now).map_err(je)?;
    let writes: Vec<serde_json::Value> = writes
        .into_iter()
        .map(|w| {
            serde_json::json!({
                "collection": w.collection,
                "rkey": w.rkey,
                "value": String::from_utf8_lossy(&w.bytes),
            })
        })
        .collect();
    out(&serde_json::json!({ "commentID": id, "writes": writes }))
}

/// What taking a comment back deletes, in order, as JSON `[{collection, rkey}]`.
#[wasm_bindgen]
pub fn comment_withdrawal_plan(item_json: String, comment_id: String) -> Result<String, JsValue> {
    let (target, _) = pin_curator::item_from_json(&item_json).map_err(je)?;
    let deletes: Vec<serde_json::Value> = pin_curator::comment_withdrawal(&target, &comment_id)
        .into_iter()
        .map(|(collection, rkey)| serde_json::json!({ "collection": collection, "rkey": rkey }))
        .collect();
    out(&deletes)
}

/// Where a gesture on the item the frontend names lives in `endorse/`.
#[wasm_bindgen]
pub fn gesture_rkey(kind: String, item_json: String) -> Result<String, JsValue> {
    let (target, _) = pin_curator::item_from_json(&item_json).map_err(je)?;
    Ok(pin_curator::endorse_rkey(&kind, &target))
}

/// The record a gesture would write over `held_json`, as the exact JSON to store, or
/// `undefined` when what is held already says the same — `endorse_gesture`'s rules apart
/// from any doc. For the integration tier, whose doc is a map.
#[wasm_bindgen]
pub fn gesture_record(
    app_key_hex: String,
    kind: String,
    item_json: String,
    reference: Option<String>,
    held_json: Option<String>,
    now: String,
) -> Result<Option<String>, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 32 bytes of hex"))?;
    let (target, version) = pin_curator::item_from_json(&item_json).map_err(je)?;
    let held: Option<serde_json::Value> = held_json.and_then(|h| serde_json::from_str(&h).ok());
    let record = pin_curator::record_for(
        &app_key,
        &kind,
        &target,
        &version,
        reference.as_deref(),
        held.as_ref(),
        &now,
    )
    .map_err(je)?;
    record
        .map(|r| serde_json::to_string(&r).map_err(je))
        .transpose()
}

/// Write a record. `value` is opaque bytes (the app's encrypted blob).
#[wasm_bindgen]
pub async fn put_record(collection: String, rkey: String, value: Vec<u8>) -> Result<(), JsValue> {
    let eng = engine()?;
    eng.doc
        .set_bytes(eng.author_id, record_key(&collection, &rkey), value)
        .await
        .map_err(je)?;
    Ok(())
}

/// Read a record's bytes, or `undefined` if absent.
#[wasm_bindgen]
pub async fn get_record(collection: String, rkey: String) -> Result<Option<Vec<u8>>, JsValue> {
    let eng = engine()?;
    let entry = eng
        .doc
        .get_exact(eng.author_id, record_key(&collection, &rkey), false)
        .await
        .map_err(je)?;
    match entry {
        None => Ok(None),
        Some(e) => {
            let bytes = eng.blobs.get_bytes(e.content_hash()).await.map_err(je)?;
            Ok(Some(bytes.to_vec()))
        }
    }
}

/// Delete a record (tombstone).
#[wasm_bindgen]
pub async fn delete_record(collection: String, rkey: String) -> Result<(), JsValue> {
    let eng = engine()?;
    eng.doc
        .del(eng.author_id, record_key(&collection, &rkey))
        .await
        .map_err(je)?;
    Ok(())
}

/// Report every change to this instance's own doc, as `(collection, rkey, kind)`.
///
/// This is the repo's CHANGE FEED — the "state out" half of repo-as-only-contract.
/// The frontend never has to ask whether a record moved: whatever wrote it (a peer's
/// device syncing in, or this instance's own Curator work) announces it, and one
/// listener routes by collection to decide what to re-read. It replaces per-feature
/// polling, which is what the app did before: each consumer that cared about a
/// background write ran its own timer, and every new Curator job would have added
/// another.
///
/// Faithful, not filtered — the engine reports what happened and the frontend decides
/// what it means:
///   - Record events (`insert-local` / `insert-remote`) carry `collection` + `rkey`,
///     split by `pin_derive::parse_record_key` so both engines decompose keys the
///     same way.
///   - Stream-level events (`content-ready`, `sync-finished`, neighbor up/down) aren't
///     about one record and carry EMPTY strings for both. `content-ready` in
///     particular still matters: iroh-blobs content LAGS the entry, so a reader that
///     acted only on `insert-remote` can find the value not yet readable. An empty
///     collection means "something landed — re-check what you care about."
///   - Local writes are reported too, so a consumer can see its own write land.
///     Filtering them out is the caller's job (`isRemoteChange` in docs.ts).
///
/// One pump per engine; a second call is a no-op. Only `open()` (which rebuilds the
/// engine) clears that.
#[wasm_bindgen]
pub async fn subscribe_doc_changes(on_change: js_sys::Function) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.changes_subscribed.replace(true) {
        return Ok(());
    }
    let mut events = eng.doc.subscribe().await.map_err(je)?;
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(res) = events.next().await {
            let (kind, key) = match &res {
                Ok(ev) => live_event_parts(ev),
                Err(e) => (EV_ERROR, e.to_string()),
            };
            let (collection, rkey) = parse_record_key(&key).unwrap_or(("", ""));
            // Ignore a JS callback throw; keep pumping.
            let _ = on_change.call3(
                &JsValue::NULL,
                &JsValue::from_str(collection),
                &JsValue::from_str(rkey),
                &JsValue::from_str(kind),
            );
        }
    });
    Ok(())
}

/// Start the Curator's subscription pull loop in this tab.
///
/// The same loop the desktop Curator runs, from the same crate — a tab is a shorter-
/// lived instance of the Curator, not a lesser one. What differs is uptime: this stops
/// when the tab closes, and a desktop's doesn't.
///
/// Reports each pass to `on_pass` as a JSON `PullOutcome` (or an error string), which
/// is diagnostics only — the loop's actual output is the records it writes, and those
/// announce themselves on the change feed.
///
/// Spawned locally rather than by the shared crate, because which executor a task
/// belongs on is a per-target question: here there is only one.
#[wasm_bindgen]
pub async fn start_pull_loop(
    app_key_hex: String,
    cadence_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.pull_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::PullContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        sia: sia(),
        app_key,
        asks: eng.asks.clone(),
        readers: Some(eng.readers.clone()),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_pull_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "cached": o.cached,
                        "gone": o.gone,
                        "dormant": o.dormant,
                        "fromPeer": o.from_peer,
                        "unresolved": o.unresolved,
                        "failed": o.failed,
                        "dropped": o.dropped,
                        "climbed": o.climb.climbed,
                        "climbRefused": o.climb.refused,
                        "climbFailed": o.climb.failed,
                        "climbUnreachable": o.climb.unreachable,
                        "climbUnpublished": o.climb.unpublished,
                        "climbGone": o.climb.gone,
                        "climbProblems": o.climb.problems,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                // Ignore a JS callback throw; the loop outlives any one report.
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the Curator's locator keep-alive loop in this tab.
///
/// The same loop the desktop runs, and it matters here for the same reason: an owned
/// channel whose locator ages off the DHT stops resolving for its subscribers, and a
/// tab is a full instance of the Curator rather than a lesser one. Uptime is what
/// differs — a tab republishes while it's open, a desktop while it's on.
///
/// Needs no Sia session: republishing re-signs a pointer that already names its object.
#[wasm_bindgen]
pub async fn start_keep_alive_loop(
    app_key_hex: String,
    cadence_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.keep_alive_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::KeepAliveContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key,
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_keep_alive_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "refreshed": o.refreshed,
                        "unknown": o.unknown,
                        "failed": o.failed,
                        "talliesRefreshed": o.tallies_refreshed,
                        "talliesFailed": o.tallies_failed,
                        "membersRefreshed": o.members_refreshed,
                        "membersFailed": o.members_failed,
                        "settings": format!("{:?}", o.settings).to_lowercase(),
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the channel-doc serve loop in this tab.
///
/// Serves each owned channel as a live replica and keeps a read ticket published, so a
/// subscriber is pushed new posts rather than polling for them. It copies the sealed
/// manifest out of the main doc verbatim, so it needs no Sia session and never sees a
/// channel's content.
#[wasm_bindgen]
pub async fn start_channel_doc_loop(
    app_key_hex: String,
    cadence_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.channel_doc_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::ChannelDocContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        docs: eng.docs.api().clone(),
        endpoint: eng.endpoint.clone(),
        app_key,
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_channel_doc_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "copied": o.copied,
                        "unchanged": o.unchanged,
                        "advertised": o.advertised,
                        "unpublished": o.unpublished,
                        "failed": o.failed,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the channel live-sync loop in this tab.
///
/// Imports each subscribed channel's doc from its author and writes what arrives into
/// `sub/<channelID>` — the same record the polling rung writes, so whatever renders is
/// already watching it.
#[wasm_bindgen]
pub async fn start_channel_sync_loop(
    app_key_hex: String,
    cadence_secs: u32,
    retry_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.channel_sync_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::ChannelSyncContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        docs: eng.docs.api().clone(),
        app_key,
        asks: eng.asks.clone(),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_channel_sync_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(retry_secs as u64),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "imported": o.imported,
                        "held": o.held,
                        "watching": o.watching,
                        "unavailable": o.unavailable,
                        "failed": o.failed,
                        "pushed": o.pushed,
                        "stale": o.stale,
                        "tallies": o.tallies,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the doc-to-Sia snapshot loop in this tab.
///
/// The identity's durability floor: whatever is in the doc, mirrored to Sia and named
/// by a published locator. One writer, reading the doc — it replaces a snapshot that
/// two React effects each took on their own debounce, racing on one pointer.
#[wasm_bindgen]
pub async fn start_snapshot_loop(
    app_key_hex: String,
    cadence_secs: u32,
    settle_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.snapshot_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::SnapshotContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        sia: sia(),
        app_key,
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_snapshot_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(settle_secs as u64),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "unchanged": o.unchanged,
                        "records": o.records,
                        "chunks": o.chunks,
                        "chunksUploaded": o.chunks_uploaded,
                        "url": o.url,
                        "published": o.published,
                        "pruned": o.pruned,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the repack loop in this tab.
///
/// The same loop the desktop Curator runs — scheduling isn't a capability boundary, so
/// a tab that's open tidies its own storage rather than waiting for a machine that
/// might not exist. It needs a connected Sia session, since every leg of a pass is a
/// Sia call.
///
/// `now_secs` and `now_iso` come from the caller: wasm has no system clock, and the
/// loop is the wrong place to learn about one.
#[wasm_bindgen]
pub async fn start_repack_loop(
    app_key_hex: String,
    cadence_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.repack_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::RepackContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        sia: sia(),
        app_key,
        asks: eng.asks.clone(),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_repack_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            || (js_sys::Date::now() / 1000.0) as i64,
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                let report = match &result {
                    Ok(Some(o)) => serde_json::json!({
                        "reclaimedSlabs": o.reclaimed_slabs,
                        "moved": o.moved,
                        "channels": o.channels,
                        "pins": o.pins,
                    })
                    .to_string(),
                    Ok(None) => serde_json::json!({ "idle": true }).to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the pending-command loop in this tab: it finishes what a command accepted
/// (`pin_curator::pending`). The loop the desktop runs; it needs a connected Sia session,
/// since finishing is commits and deletes. Idempotent.
#[wasm_bindgen]
pub async fn start_pending_loop(app_key_hex: String) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.pending_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::PendingContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key,
        asks: eng.asks.clone(),
        publisher: pin_curator::SiaPublisher(pin_curator::OwnManifestContext {
            doc: eng.doc.clone(),
            blobs: (*eng.blobs).clone(),
            author_id: eng.author_id,
            app_key,
            sia: sia(),
            asks: eng.asks.clone(),
        }),
        #[cfg(target_arch = "wasm32")]
        staging: Some(staging().await),
        #[cfg(not(target_arch = "wasm32"))]
        staging: None,
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_pending_loop(
            ctx,
            || (js_sys::Date::now() / 1000.0) as i64,
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                if let Err(e) = result {
                    log::warn!("curator pending: {e}");
                }
            },
        )
        .await
    });
    Ok(())
}

/// Start this instance's registration loop in this tab.
///
/// A tab is a real endpoint of this identity — it can be synced with and dialed over
/// its relay — so it belongs in the published set while it's open. It registers as NOT
/// durable, which is the honest difference: a desktop stays up, a tab doesn't, and a
/// peer choosing among endpoints should know which is which.
#[wasm_bindgen]
pub async fn start_instance_loop(
    cadence_secs: u32,
    retry_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.instance_running.replace(true) {
        return Ok(());
    }
    let ctx = pin_curator::InstanceContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        node_id: eng.endpoint.id().to_string(),
        durable: false,
    };
    // The home relay, read per pass rather than captured: a tab is relay-only, and the
    // endpoint reaches its relay some time after binding — so the first pass usually has
    // nothing to report and a later one fills it in.
    let endpoint = eng.endpoint.clone();
    let relay = move || {
        endpoint.addr().addrs.iter().find_map(|a| match a {
            iroh::TransportAddr::Relay(url) => Some(url.to_string()),
            _ => None,
        })
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_instance_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(retry_secs as u64),
            // js_sys::Date rather than SystemTime, which panics on this target.
            || (js_sys::Date::now() / 1000.0) as u64,
            relay,
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({ "live": o.live, "pruned": o.pruned }).to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the instance rendezvous loop in this tab — advertise where this tab can be
/// reached, and sync with the identity's other instances.
///
/// A tab is a full peer here, not a client: it publishes its own ticket and can be
/// synced FROM as well as syncing TO. It advertises as not-durable, which is the honest
/// difference — a peer choosing among endpoints should know which one will still be
/// there in an hour.
#[wasm_bindgen]
pub async fn start_rendezvous_loop(
    app_key_hex: String,
    cadence_secs: u32,
    retry_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.rendezvous_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::RendezvousContext {
        doc: eng.doc.clone(),
        endpoint: eng.endpoint.clone(),
        app_key,
        instance_id: eng.endpoint.id().to_string(),
        durable: false,
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_rendezvous_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(retry_secs as u64),
            // js_sys::Date rather than SystemTime, which panics on this target.
            || (js_sys::Date::now() / 1000.0) as u64,
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "advertised": o.advertised,
                        "dialable": o.dialable,
                        "peers": o.peers,
                        "reached": o.reached,
                        "syncing": o.syncing,
                        "unreachable": o.unreachable,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the engagement loop in this tab — read what the graph endorsed, hold what
/// verifies, publish a tally per subject.
///
/// The same loop a desktop runs, from the same crate. A tab reaches the network exactly as
/// well while it is open, so there is nothing about crawling that differs by device; what
/// differs is only how long it stays open to keep doing it.
#[wasm_bindgen]
pub async fn start_engagement_loop(
    app_key_hex: String,
    cadence_secs: u32,
    crawl_every: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.engagement_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let ctx = pin_curator::EngagementContext {
        net: pin_curator::net::LiveNetwork::new(sia()).with_peers(pin_curator::net::PeerRoute {
            readers: eng.readers.clone(),
            doc: eng.doc.clone(),
            blobs: (*eng.blobs).clone(),
            author_id: eng.author_id,
        }),
        // Everything held, which is what this means until there is somewhere to review a
        // comment held back.
        comment_policy: Default::default(),
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        docs: eng.docs.api().clone(),
        sia: sia(),
        app_key,
        inbox: eng.hey_inbox.clone(),
        instance_id: eng.endpoint.id().to_string(),
        fold_lock: Default::default(),
        pointer_checks: Default::default(),
        floor_lock: Default::default(),
        asks: eng.asks.clone(),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_engagement_loop(
            ctx,
            own_did,
            std::time::Duration::from_secs(cadence_secs as u64),
            crawl_every,
            // From JS: neither SystemTime nor a date formatter is available on this target.
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "reached": o.reached,
                        "unreachable": o.unreachable,
                        "added": o.added,
                        "withdrawn": o.withdrawn,
                        "heldBack": o.held_back + o.comments.held_back + o.mentions.held_back,
                        "turnedAway": o.turned_away,
                        "knocked": o.knocked,
                        "knocksRejected": o.knocks_rejected,
                        "knocksNotOurs": o.knocks_not_ours,
                        "staleKnocks": o.stale_knocks,
                        "knocksRefused": o.knocks_refused,
                        "retractionsApplied": o.retractions_applied,
                        "retractionsRejected": o.retractions_rejected,
                        "retractionsNotOurs": o.retractions_not_ours,
                        "retractionsIgnored": o.retractions_ignored,
                        "knocksTaken": o.knocks_taken,
                        "floorLane": o.floor_lane,
                        "folded": o.folded,
                        "owed": o.owed,
                        "owedLeft": o.owed_left,
                        "floors": o.floors,
                        "tallies": o.tallies,
                        "cleared": o.cleared,
                        "rejected": o.rejected,
                        "notOurs": o.not_ours,
                        "published": o.published,
                        "publishFailed": o.publish_failed,
                        "membersPublished": o.members_published,
                        "membersFailed": o.members_failed,
                        "invitations": o.invitations,
                        "membersLeft": o.members_left,
                        "membersPointed": o.members_pointed,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// A page landing on somebody (`pin_curator::visit_person`): read them along the ladder,
/// record them and the sighting, and answer with what was found — `{"kind":"read","record":
/// …,"freshness":"fresh"|"held"}`, `{"kind":"absent"}` or `{"kind":"unreachable","reason":
/// …}`. Needs the engine, not the discovery loop.
#[wasm_bindgen]
pub async fn visit_person(app_key_hex: String, did: String) -> Result<String, JsValue> {
    read_person_command(app_key_hex, did, true).await
}

/// Read somebody for a screen that is not looking at them — a name, a portal, a follow
/// (`pin_curator::look_up_person`): as `visit_person`, with no sighting.
#[wasm_bindgen]
pub async fn look_up_person(app_key_hex: String, did: String) -> Result<String, JsValue> {
    read_person_command(app_key_hex, did, false).await
}

async fn read_person_command(
    app_key_hex: String,
    did: String,
    looked_at: bool,
) -> Result<String, JsValue> {
    let eng = engine()?;
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let ctx = pin_curator::DiscoverContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        net: pin_curator::net::LiveNetwork::new(sia()).with_peers(pin_curator::net::PeerRoute {
            readers: eng.readers.clone(),
            doc: eng.doc.clone(),
            blobs: (*eng.blobs).clone(),
            author_id: eng.author_id,
        }),
        app_key,
        asks: eng.asks.clone(),
    };
    let now: String = js_sys::Date::new_0().to_iso_string().into();
    let visit = if looked_at {
        pin_curator::visit_person(&ctx, &own_did, &did, &now).await
    } else {
        pin_curator::look_up_person(&ctx, &own_did, &did, &now).await
    };
    serde_json::to_string(&visit).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// A page landing on a channel: read it now through the crawl's network, record the
/// sighting, and answer with what was found, as JSON — `{"kind":"read","manifest":…}`,
/// `membersOnly` with its profile, `notInvited`, `opening`, `absent` or `unreachable`.
/// Needs the engine, not the discovery loop.
#[wasm_bindgen]
pub async fn visit_channel(
    app_key_hex: String,
    channel_key: &[u8],
    author: String,
) -> Result<String, JsValue> {
    let key = key32(channel_key)?;
    let eng = engine()?;
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let ctx = pin_curator::DiscoverContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        net: pin_curator::net::LiveNetwork::new(sia()).with_peers(pin_curator::net::PeerRoute {
            readers: eng.readers.clone(),
            doc: eng.doc.clone(),
            blobs: (*eng.blobs).clone(),
            author_id: eng.author_id,
        }),
        app_key,
        asks: eng.asks.clone(),
    };
    let now: String = js_sys::Date::new_0().to_iso_string().into();
    let visit = pin_curator::visit_channel(&ctx, &own_did, &key, &author, &now).await;
    serde_json::to_string(&visit).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Start the discovery loop in this tab — go and read some of the identities this one
/// knows about and has never looked at.
///
/// A tab resolves and downloads exactly as well as a desktop, so this is the same loop
/// from the same crate. What differs is only how long it stays open to keep going: a tab
/// that reads eight identities and closes has genuinely widened the circle, because what
/// it recorded is in the doc every instance of this identity syncs.
#[wasm_bindgen]
pub async fn start_discover_loop(
    app_key_hex: String,
    cadence_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.discover_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let ctx = pin_curator::DiscoverContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        net: pin_curator::net::LiveNetwork::new(sia()).with_peers(pin_curator::net::PeerRoute {
            readers: eng.readers.clone(),
            doc: eng.doc.clone(),
            blobs: (*eng.blobs).clone(),
            author_id: eng.author_id,
        }),
        app_key,
        asks: eng.asks.clone(),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_discover_loop(
            ctx,
            own_did,
            std::time::Duration::from_secs(cadence_secs as u64),
            // From JS: neither SystemTime nor a date formatter is available on this target.
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "held": o.held,
                        "frontier": o.frontier,
                        "first": o.first,
                        "refresh": o.refresh,
                        "sighted": o.sighted,
                        "cached": o.cached,
                        "unread": o.unread,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the delivery loop in this tab — knock this identity's endorsements through to
/// the people they are about.
///
/// A tab dials exactly as well as a desktop, so this is the same loop from the same crate.
/// What differs is only how long it stays open to keep making the attempt — and an
/// endorsement it doesn't get to is one the next instance picks up, since the mark that
/// says what has been delivered lives in the doc they share.
#[wasm_bindgen]
pub async fn start_deliver_loop(
    app_key_hex: String,
    cadence_secs: u32,
    retry_secs: u32,
    settle_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.deliver_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let ctx = pin_curator::DeliverContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        endpoint: eng.endpoint.clone(),
        app_key,
        sia: Some(sia()),
    };
    let asked = eng.asks.deliver_asked();
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_deliver_loop(
            ctx,
            asked,
            own_did,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(retry_secs as u64),
            std::time::Duration::from_secs(settle_secs as u64),
            || js_sys::Date::new_0().to_iso_string().into(),
            |result| {
                let report = match result {
                    Ok(o) => serde_json::json!({
                        "delivered": o.delivered,
                        "already": o.already,
                        "unreachable": o.unreachable,
                        "noTarget": o.no_target,
                        "own": o.own,
                        "retracted": o.retracted,
                        "retractFailed": o.retract_failed,
                        "dropped": o.dropped,
                        "withheld": o.withheld,
                        "unconfirmed": o.unconfirmed,
                        "mentions": o.mentions,
                        "mentionsUnreachable": o.mentions_unreachable,
                        "mentionsRecalled": o.mentions_recalled,
                        "mentionsRecallFailed": o.mentions_recall_failed,
                        "invitations": o.invitations,
                        "invitationsUnreachable": o.invitations_unreachable,
                        "moved": o.moved,
                        "movedUnreachable": o.moved_unreachable,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// Start the identity-publishing loop in this tab — one packet under the did:dht key
/// carrying the directory pointer, the doc namespace, and every live endpoint.
///
/// A tab publishes the same record a desktop does, from the same crate, because both
/// assemble it from the doc rather than from what they happen to know locally. That's
/// what stopped them overwriting each other.
#[wasm_bindgen]
pub async fn start_identity_loop(
    app_key_hex: String,
    namespace_id: String,
    cadence_secs: u32,
    retry_secs: u32,
    settle_secs: u32,
    on_pass: js_sys::Function,
) -> Result<(), JsValue> {
    let eng = engine()?;
    if eng.identity_running.replace(true) {
        return Ok(());
    }
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let ctx = pin_curator::IdentityContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        sia: sia(),
        app_key,
        namespace_id,
        asks: eng.asks.clone(),
    };
    wasm_bindgen_futures::spawn_local(async move {
        pin_curator::run_identity_loop(
            ctx,
            std::time::Duration::from_secs(cadence_secs as u64),
            std::time::Duration::from_secs(retry_secs as u64),
            std::time::Duration::from_secs(settle_secs as u64),
            // Both clocks come from JS: neither SystemTime nor a date formatter is
            // available on this target.
            || js_sys::Date::new_0().to_iso_string().into(),
            || (js_sys::Date::now() / 1000.0) as u64,
            |result| {
                let report = match &result {
                    Ok(o) => serde_json::json!({
                        "uploaded": o.uploaded,
                        "published": o.published,
                        "unchanged": o.unchanged,
                        "endpoints": o.endpoints,
                        "empty": o.empty,
                        // A comment on a channel whose key is no longer held here is left
                        // out rather than published in the clear. Surfaced because it is the
                        // one number here that means something the user wrote is not going
                        // out.
                        "commentsUnsealable": o.comments_unsealable,
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({ "error": e }).to_string(),
                };
                let _ = on_pass.call1(&JsValue::NULL, &JsValue::from_str(&report));
            },
        )
        .await
    });
    Ok(())
}

/// This instance's iroh network status, classified EXACTLY as the native Curator
/// does (see src-tauri/src/curator.rs) so the Curate page can render one interface
/// over both — a browser tab is a full peer, not a lesser tier, and its status
/// should read the same way.
///
/// The honest browser differences show up as values, not missing fields:
/// `directAddrs` is normally empty because a tab has no listening socket, so every
/// path runs through a relay. `online` (a relay is connected) is therefore what
/// makes this tab dialable — by a peer that already holds its ADDRESS, since
/// discovery-by-bare-id doesn't resolve in wasm (see the note on `start_sync`).
/// `rpcServing` / `heyQueued` are real here too: the Router accepts the same
/// pin-keeper/0 ALPN the native Curator does.
#[wasm_bindgen]
pub fn status() -> Result<JsValue, JsValue> {
    let eng = engine()?;
    let addr = eng.endpoint.addr();
    let relays = js_sys::Array::new();
    let direct = js_sys::Array::new();
    let other = js_sys::Array::new();
    for a in &addr.addrs {
        let s = JsValue::from_str(&format!("{a:?}"));
        if a.is_relay() {
            relays.push(&s);
        } else if a.is_ip() {
            direct.push(&s);
        } else {
            other.push(&s);
        }
    }
    let obj = js_sys::Object::new();
    let set = |k: &str, v: &JsValue| {
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str(k), v);
    };
    set("nodeId", &JsValue::from_str(&eng.endpoint.id().to_string()));
    set("online", &JsValue::from_bool(relays.length() > 0));
    set("relays", &relays);
    set("directAddrs", &direct);
    set("otherAddrs", &other);
    // The Router is spawned in `open`, so an engine that exists is serving.
    set("rpcServing", &JsValue::from_bool(true));
    set(
        "heyQueued",
        &JsValue::from_f64(pin_rpc::queued(&eng.hey_inbox) as f64),
    );
    Ok(obj.into())
}

/// List the rkeys under a collection (entries whose key starts with `collection/`).
/// Returns a JS array of strings.
#[wasm_bindgen]
pub async fn list_records(collection: String) -> Result<JsValue, JsValue> {
    let eng = engine()?;
    let prefix = collection_prefix(&collection);
    let mut stream = Box::pin(eng.doc.get_many(Query::all().build()).await.map_err(je)?);
    let arr = js_sys::Array::new();
    while let Some(res) = stream.next().await {
        let entry = res.map_err(je)?;
        let key = String::from_utf8_lossy(entry.key());
        if let Some(rkey) = key.strip_prefix(&prefix) {
            arr.push(&JsValue::from_str(rkey));
        }
    }
    Ok(arr.into())
}

/// Every record in the doc, as `{collection, rkey}` pairs (JSON). Used to snapshot the
/// whole doc (docsMirror).
///
/// The key is split HERE, by `pin_derive`'s `RecordKey`, rather than handed over raw
/// for the frontend to split — so this engine and the desktop's decompose keys with
/// one definition. Keys that aren't record keys are skipped: a whole-doc snapshot
/// shouldn't fail over one stray key.
#[wasm_bindgen]
pub async fn list_all() -> Result<String, JsValue> {
    let eng = engine()?;
    let mut stream = Box::pin(eng.doc.get_many(Query::all().build()).await.map_err(je)?);
    let mut keys = Vec::new();
    while let Some(res) = stream.next().await {
        let entry = res.map_err(je)?;
        if let Some(parsed) = RecordKey::parse(&String::from_utf8_lossy(entry.key())) {
            keys.push(parsed);
        }
    }
    out(&keys)
}

// ── Live sync ──────────────────────────────────────────────────────────────
// The browser opens its own replica of the AppKey-derived namespace (via `open`);
// the Curator opens the SAME namespace (same recovery phrase -> same AppKey -> same
// HKDF). `start_sync` joins the Curator as a sync peer so the two replicas reconcile
// live over iroh — the front end of the Curator. `share` is the symmetric verb (a
// tab can serve for dev). Same-identity: both hold the write capability already, so
// the ticket only carries where to reach the peer.

/// Produce a shareable DocTicket for this identity's doc (write capability + this
/// node's relay address). A peer imports it to sync. Lets a second browser tab act
/// as a sync counterpart during dev.
#[wasm_bindgen]
pub async fn share() -> Result<String, JsValue> {
    let eng = engine()?;
    let ticket = pin_curator::doc_ticket(&eng.doc, eng.capability.clone(), &eng.endpoint)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(ticket.to_string())
}

/// Join the peer(s) in `ticket` and live-sync this identity's doc with them.
/// `on_event` is invoked with a short label string per `LiveEvent` (insert-local /
/// insert-remote / sync-finished / neighbor-up|down) so the UI can show the loop is
/// alive. Subscribes BEFORE starting sync (mirroring iroh-docs' import_and_subscribe)
/// so no events are missed; the event pump runs on the local executor for the life
/// of the engine.
///
/// NOTE (2026-07-25): the peer coordinates MUST include an address — the ticket
/// carries node id + relay URL + direct addrs. Dialing by a bare node id (letting
/// iroh discovery resolve it) does NOT work in the relay-only wasm/browser build
/// (no DNS resolver in the sandbox), so a rendezvous must publish the ticket/addr,
/// not just the id.
#[wasm_bindgen]
pub async fn start_sync(ticket: String, on_event: js_sys::Function) -> Result<(), JsValue> {
    let eng = engine()?;
    let ticket = DocTicket::from_str(&ticket).map_err(je)?;
    let mut events = eng.doc.subscribe().await.map_err(je)?;
    eng.doc.start_sync(ticket.nodes).await.map_err(je)?;
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(res) = events.next().await {
            let label = match res {
                Ok(ev) => live_event_label(&ev),
                Err(e) => format!("error: {e}"),
            };
            // Ignore a JS callback throw; keep pumping.
            let _ = on_event.call1(&JsValue::NULL, &JsValue::from_str(&label));
        }
    });
    Ok(())
}

// ── Channel docs ───────────────────────────────────────────────────────────
// The top rung of the content-resolution ladder: instead of polling a channel's
// pkarr locator and re-fetching its manifest from Sia, a subscriber holds a live
// replica of the channel's own doc and is PUSHED updates as the author writes.
//
// Capability shape (settled 2026-07-28, probe-verified): the author holds the WRITE
// capability, derived from a seed only they can compute (AppKey + channelID). They
// hand subscribers a `ShareMode::Read` DocTicket, published to a `K`-derived pkarr
// record. Deriving the namespace from `K` instead would have been simpler, but a
// namespace secret IS the write capability — every subscriber could then write to
// (and spam) the author's channel doc. A read ticket also carries the author's node
// id + relay address, so it answers "where do I dial" in the same field.
//
// Two consequences worth holding:
//   - Reads here are author-AGNOSTIC (see `get_channel_record`), which is only safe
//     BECAUSE the capability is read-only for everyone but the author.
//   - A ticket must be minted while the endpoint is ONLINE and refreshed as
//     addresses change: `share` snapshots whatever addresses are known right now,
//     and a ticket with no relay URL is undialable from a browser (which has no
//     discovery — see the NOTE on `start_sync`).

/// Look up an open channel replica. Clones the `Doc` out (cheap) so no `RefCell`
/// borrow is ever held across an await.
fn channel_doc(eng: &Engine, ns_id: &str) -> Result<Doc, JsValue> {
    eng.channels
        .borrow()
        .get(ns_id)
        .cloned()
        .ok_or_else(|| JsValue::from_str(&format!("channel doc {ns_id} is not open")))
}

/// Author side: open (or reopen) the write replica of a channel's doc from its
/// 32-byte namespace seed. Returns the namespace id. Idempotent — opening the same
/// channel twice reuses the replica rather than rebuilding it.
///
/// The seed is derived by the app (from the AppKey + channelID) and handed in as
/// hex, rather than derived here from an `info` in `pin-derive`: since one
/// implementation computes it for both engines, there are no two copies to drift.
#[wasm_bindgen]
pub async fn open_channel_doc(ns_seed_hex: String) -> Result<String, JsValue> {
    let eng = engine()?;
    let seed = decode_hex32(&ns_seed_hex).ok_or_else(|| {
        JsValue::from_str("channel namespace seed must be 32 bytes (64 hex chars)")
    })?;
    let ns = NamespaceSecret::from_bytes(&seed);
    let ns_id = ns.id().to_string();
    if eng.channels.borrow().contains_key(&ns_id) {
        return Ok(ns_id);
    }
    let doc = eng
        .docs
        .api()
        .import_namespace(Capability::Write(ns))
        .await
        .map_err(je)?;
    eng.channels.borrow_mut().insert(ns_id.clone(), doc);
    Ok(ns_id)
}

/// Author side: mint a READ-mode ticket for a channel doc — the capability a
/// subscriber imports. Read-mode, so holding it can never write to the doc.
/// Call this while online; the ticket freezes the addresses known at this moment.
#[wasm_bindgen]
pub async fn share_channel_doc(ns_id: String) -> Result<String, JsValue> {
    let eng = engine()?;
    let doc = channel_doc(&eng, &ns_id)?;
    let ticket = pin_curator::doc_ticket(&doc, Capability::Read(doc.id()), &eng.endpoint)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(ticket.to_string())
}

/// Subscriber side: import a channel's read ticket and live-sync it. Returns the
/// namespace id. `on_event(nsID, kind, key)` fires per `LiveEvent` — structured
/// rather than one string so the frontend never parses a label, and the desktop's
/// Tauri-event payload carries the same three fields.
///
/// Uses `import_and_subscribe`, which subscribes BEFORE starting sync — so the first
/// reconciliation's events can't be missed (the initial catch-up is exactly the one
/// we most want to see).
#[wasm_bindgen]
pub async fn import_channel_doc(
    ticket: String,
    on_event: js_sys::Function,
) -> Result<String, JsValue> {
    let eng = engine()?;
    let ticket = DocTicket::from_str(&ticket).map_err(je)?;
    let (doc, events) = eng
        .docs
        .api()
        .import_and_subscribe(ticket)
        .await
        .map_err(je)?;
    let ns_id = doc.id().to_string();
    eng.channels.borrow_mut().insert(ns_id.clone(), doc);

    let ns_for_events = ns_id.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let mut events = Box::pin(events);
        while let Some(res) = events.next().await {
            let (kind, key) = match &res {
                Ok(ev) => live_event_parts(ev),
                Err(e) => (EV_ERROR, e.to_string()),
            };
            // Ignore a JS callback throw; keep pumping.
            let _ = on_event.call3(
                &JsValue::NULL,
                &JsValue::from_str(&ns_for_events),
                &JsValue::from_str(kind),
                &JsValue::from_str(&key),
            );
        }
    });
    Ok(ns_id)
}

/// Write a record into a channel doc (author side only — a read replica rejects it
/// with "Attempted to insert to read only replica").
#[wasm_bindgen]
pub async fn put_channel_record(
    ns_id: String,
    collection: String,
    rkey: String,
    value: Vec<u8>,
) -> Result<(), JsValue> {
    let eng = engine()?;
    let doc = channel_doc(&eng, &ns_id)?;
    doc.set_bytes(eng.author_id, record_key(&collection, &rkey), value)
        .await
        .map_err(je)?;
    Ok(())
}

/// Read a record from a channel doc, or `undefined` if absent.
///
/// Author-AGNOSTIC (`single_latest_per_key`, no author filter) — deliberately. On the
/// subscriber side the entry was written by the channel owner, whose `AuthorId` we
/// don't hold and would otherwise have to publish. Safe because the capability is
/// read-only for everyone but the owner: any entry at this key IS theirs. This is the
/// simplification the read-ticket choice buys.
#[wasm_bindgen]
pub async fn get_channel_record(
    ns_id: String,
    collection: String,
    rkey: String,
) -> Result<Option<Vec<u8>>, JsValue> {
    let eng = engine()?;
    let doc = channel_doc(&eng, &ns_id)?;
    let entry = doc
        .get_one(
            Query::single_latest_per_key()
                .key_exact(record_key(&collection, &rkey))
                .build(),
        )
        .await
        .map_err(je)?;
    match entry {
        None => Ok(None),
        Some(e) => {
            let bytes = eng.blobs.get_bytes(e.content_hash()).await.map_err(je)?;
            Ok(Some(bytes.to_vec()))
        }
    }
}

/// Delete a record from a channel doc (author side).
#[wasm_bindgen]
pub async fn delete_channel_record(
    ns_id: String,
    collection: String,
    rkey: String,
) -> Result<(), JsValue> {
    let eng = engine()?;
    let doc = channel_doc(&eng, &ns_id)?;
    doc.del(eng.author_id, record_key(&collection, &rkey))
        .await
        .map_err(je)?;
    Ok(())
}

/// The namespace ids of every channel doc currently open. Lets the app avoid
/// re-importing one it already holds, and gives the Curate page something to show.
#[wasm_bindgen]
pub fn channel_doc_namespaces() -> Result<JsValue, JsValue> {
    let eng = engine()?;
    let arr = js_sys::Array::new();
    for ns in eng.channels.borrow().keys() {
        arr.push(&JsValue::from_str(ns));
    }
    Ok(arr.into())
}

/// Split a `LiveEvent` into its shared `kind` (see `pin_derive`'s `EV_*`) and the
/// entry key it concerns, empty when the event isn't about one entry. The native
/// Curator maps its own `LiveEvent` to the same pair, so the frontend gets one
/// vocabulary from both engines.
fn live_event_parts(ev: &LiveEvent) -> (&'static str, String) {
    match ev {
        LiveEvent::InsertLocal { entry } => (
            EV_INSERT_LOCAL,
            String::from_utf8_lossy(entry.key()).to_string(),
        ),
        LiveEvent::InsertRemote { entry, .. } => (
            EV_INSERT_REMOTE,
            String::from_utf8_lossy(entry.key()).to_string(),
        ),
        LiveEvent::ContentReady { .. } => (EV_CONTENT_READY, String::new()),
        LiveEvent::PendingContentReady => (EV_PENDING_CONTENT_READY, String::new()),
        LiveEvent::NeighborUp(_) => (EV_NEIGHBOR_UP, String::new()),
        LiveEvent::NeighborDown(_) => (EV_NEIGHBOR_DOWN, String::new()),
        LiveEvent::SyncFinished(_) => (EV_SYNC_FINISHED, String::new()),
    }
}

/// The one-line form, for `start_sync`'s status callback (the sync panel displays it).
/// Built from the same parts so there's only ever one spelling.
fn live_event_label(ev: &LiveEvent) -> String {
    let (kind, key) = live_event_parts(ev);
    if key.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} {key}")
    }
}

// --- Key derivations ---------------------------------------------------------
//
// Thin wasm-bindgen wrappers over `pin_derive`, so the browser reaches the SAME
// derivations the native Curator calls directly rather than reimplementing them in
// TypeScript. Pure functions — no engine, no network — but they still need the wasm
// module instantiated, which `core/wasm.ts` handles for every caller at once.
//
// Each returns 32 bytes (a `Uint8Array` in JS). The two IKM families are visible in
// the parameter names: `app_key` derivations are recoverable from the recovery
// phrase, `channel_key` ones are what a subscriber holding only K can reach.

/// A plaintext content fingerprint (CIDv1, raw codec, SHA-256).
///
/// Uploads already carry their own hash back from `pin-sia`, so nothing in the
/// production path calls this — it exists for bytes the app holds without having just
/// uploaded them, which today means the integration tier's fake client.
#[wasm_bindgen]
pub fn content_hash(bytes: &[u8]) -> String {
    pin_crypto::content_hash(bytes)
}

// --- the channel locator ------------------------------------------------------
//
// A channel's durable round-trip, sequenced in `pin_channel` rather than here so the
// Curator can resolve subscribed channels natively for its pull loop without the
// sequence being written a second time.
//
// The manifest crosses as an opaque JSON string. Nothing in Rust reads a field of it,
// so modelling the type would mean a second definition of a rich nested shape with
// nothing to use it — and JSON is the plaintext inside every manifest already sealed on
// Sia regardless, so it is what has to be produced either way.

/// Commit an owned channel's manifest through the Curator: seal it as its author, upload
/// it, point the locator at it, record the publish state and the blob, reclaim the
/// generation two back, and ask delivery. Returns `Published` as JSON.
#[wasm_bindgen]
pub async fn channel_commit(
    app_key_hex: String,
    channel_key: &[u8],
    manifest_json: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    let eng = engine()?;
    let ctx = pin_curator::OwnManifestContext {
        doc: eng.doc.clone(),
        blobs: (*eng.blobs).clone(),
        author_id: eng.author_id,
        app_key,
        sia: sia(),
        asks: eng.asks.clone(),
    };
    let published = pin_curator::commit_own_manifest(&ctx, &key, &manifest_json)
        .await
        .map_err(|e| {
            log::warn!("curator manifest: commit: {e}");
            je(e)
        })?;
    serde_json::to_string(&published).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// What publishing object `id` at `url` makes of the publish state `prev_json`, and the
/// generation it frees: `{"state": …, "reclaim": id | null}`. The commit's own rule apart
/// from any network, for the integration tier's fake.
#[wasm_bindgen]
pub fn publish_state_after(
    prev_json: Option<String>,
    id: String,
    url: String,
) -> Result<String, JsValue> {
    pin_curator::after_publish_json(prev_json.as_deref(), &id, &url).map_err(je)
}

/// `manifest_json` as the own-manifest commit commits it: `conversations` set from whether the
/// channel's conversations have been published. The commit's own rule, for the integration
/// tier's fake.
#[wasm_bindgen]
pub fn manifest_stamp_conversations(
    manifest_json: String,
    published: bool,
) -> Result<String, JsValue> {
    pin_curator::stamp_conversations(&manifest_json, published).map_err(je)
}

/// Seal a payload as a channel's author would, with nothing uploaded. The integration
/// tier's fakes publish through this, so what they put in the fake world is the real
/// format rather than a lookalike.
#[wasm_bindgen]
pub fn channel_seal(
    app_key_hex: String,
    channel_key: &[u8],
    kind: &str,
    payload_json: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    let kind = pin_channel::Kind::parse(kind)
        .ok_or_else(|| JsValue::from_str(&format!("unknown object kind {kind}")))?;
    // A manifest seals as the publish path seals it: no read key for a channel only its
    // members may read. At the first epoch, because a fake world has no roster and nobody
    // in it has been removed — what `manifest_sealing` would work out from an empty tree.
    let members_only =
        kind == pin_channel::Kind::Manifest && pin_curator::manifest_is_members_only(&payload_json);
    pin_channel::seal(
        &pin_channel::author_sealing_at(&app_key, &key, 0, members_only),
        kind,
        payload_json.as_bytes(),
    )
    .map_err(je)
}

/// Seal a channel's tallies as its author would, with `followers` in the head and the body
/// for members only when it is given — a private channel's tallies — and the public way
/// when it is not. For the integration tier's fakes, as `channel_seal` is.
#[wasm_bindgen]
pub fn channel_seal_tallies(
    app_key_hex: String,
    channel_key: &[u8],
    payload_json: String,
    followers: Option<u32>,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    pin_channel::seal_tallies(
        &pin_channel::author_sealing_at(&app_key, &key, 0, followers.is_some()),
        payload_json.as_bytes(),
        followers.map(u64::from),
    )
    .map_err(je)
}

/// A tallies blob's follower count, from its head alone, or `undefined` when it carries
/// none. Pure: for a blob already in hand.
#[wasm_bindgen]
pub fn channel_open_follower_count(
    channel_key: &[u8],
    author: String,
    blob: String,
) -> Result<Option<u32>, JsValue> {
    let key = key32(channel_key)?;
    pin_channel::open_follower_count(&key, &blob, pin_channel::Signer::Author(&author))
        .map(|n| n.map(saturate))
        .map_err(je)
}

/// A count as JavaScript takes it. Saturating: a count past four billion reads as the
/// largest one representable rather than wrapping to a small one.
fn saturate(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Read a channel from K alone. `undefined` when the locator resolves to nothing, which
/// is ordinary — unpublished, or aged off the DHT.
///
/// `author` is the channel's did:dht; the manifest must be signed by it. `app_key_hex`
/// opens a manifest with no read key in its head: as its author when this identity wrote
/// it, or with a key climbed to as a member, which the open doc holds.
#[wasm_bindgen]
pub async fn channel_resolve(
    channel_key: &[u8],
    author: String,
    app_key_hex: Option<String>,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    let readers = eng.as_ref().map(|e| &e.readers);
    match pin_curator::resolve_channel(&sia(), &holdings, readers, &key, &author)
        .await
        .map_err(je)?
    {
        None => Ok(None),
        Some(resolved) => Ok(Some(
            serde_json::to_string(&resolved)
                .map_err(|e| JsValue::from_str(&format!("encode: {e}")))?,
        )),
    }
}

/// What a channel's page shows to somebody holding only K: its profile JSON, or `undefined`
/// when nothing is published or the channel shows no page to non-members.
#[wasm_bindgen]
pub async fn channel_resolve_profile(
    channel_key: &[u8],
    author: String,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), None);
    let readers = eng.as_ref().map(|e| &e.readers);
    pin_curator::resolve_channel_profile(&sia(), &holdings, readers, &key, &author)
        .await
        .map_err(je)
}

/// The profile a sealed manifest blob shows to somebody holding only K, or `undefined` when
/// its tier keeps the profile under the content key. Pure: for a blob already in hand.
#[wasm_bindgen]
pub fn channel_open_profile(
    channel_key: &[u8],
    author: String,
    blob: String,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    pin_channel::open_profile(&key, &blob, pin_channel::Signer::Author(&author)).map_err(je)
}

/// What this tab holds for opening channel objects: its doc, when one is open, and the
/// AppKey a caller passed.
fn holdings<'a>(
    eng: Option<&'a Engine>,
    blobs: Option<&'a iroh_blobs::api::Store>,
    app_key: Option<&'a [u8; 32]>,
) -> pin_curator::Holdings<'a> {
    pin_curator::Holdings {
        doc: eng.zip(blobs).map(|(e, b)| (&e.doc, b, e.author_id)),
        app_key,
    }
}

/// Re-sign a channel's current pointer to refresh its TTL, without minting a new object.
#[wasm_bindgen]
pub async fn channel_republish_pointer(
    channel_key: &[u8],
    item_url: String,
) -> Result<(), JsValue> {
    let key = key32(channel_key)?;
    pin_channel::republish_pointer(&key, &item_url)
        .await
        .map_err(je)
}

/// Point a deleted channel's manifest locator at `pin_channel::DELETED_POINTER`, keeping the
/// marker for this identity's instances to answer with (`pin_curator::mark_own_deleted`).
#[wasm_bindgen]
pub async fn channel_mark_deleted(channel_key: &[u8]) -> Result<(), JsValue> {
    let key = key32(channel_key)?;
    let eng = engine()?;
    pin_curator::mark_own_deleted(&eng.doc, eng.author_id, &key)
        .await
        .map_err(je)
}

/// What a deleted channel's manifest locator names, for the int tier's fake locator.
#[wasm_bindgen]
pub fn channel_deleted_pointer() -> String {
    pin_channel::DELETED_POINTER.to_string()
}

/// `pin_curator::ladder::decide` for the int tier's fake reads: what the pointer answered
/// (`answered` false when nobody did; `pointer_url` the URL it named, absent when none) and
/// the URL held for it, to `{"kind":"url","url","freshness"}`, `{"kind":"deleted"}`,
/// `{"kind":"absent"}` or `{"kind":"unknown"}`.
#[wasm_bindgen]
pub fn ladder_decide(answered: bool, pointer_url: Option<String>, held: Option<String>) -> String {
    use pin_curator::ladder::{decide, Missed, Pointer};
    let pointer = if answered {
        Ok(pointer_url)
    } else {
        Err("nobody answered".to_string())
    };
    match decide(pointer, held) {
        Pointer::Url { url, freshness, .. } => {
            serde_json::json!({ "kind": "url", "url": url, "freshness": freshness })
        }
        Pointer::Deleted => serde_json::json!({ "kind": "deleted" }),
        Pointer::Nothing(Missed::Absent) => serde_json::json!({ "kind": "absent" }),
        Pointer::Nothing(Missed::Unknown(_)) => serde_json::json!({ "kind": "unknown" }),
    }
    .to_string()
}

/// The messages a channel read fails with when the channel is deleted and when its object
/// is not held, for the int tier's fake locator to fail the same way.
#[wasm_bindgen]
pub fn channel_read_errors() -> Vec<String> {
    vec![
        pin_channel::READ_DELETED.to_string(),
        pin_channel::READ_GONE.to_string(),
    ]
}

/// `"deleted"`, `"gone"` or `undefined`, for a channel read's error message — see
/// `pin_channel::read_error_kind`.
#[wasm_bindgen]
pub fn channel_read_error_kind(message: &str) -> Option<String> {
    pin_channel::read_error_kind(message).map(str::to_string)
}

/// Open a sealed manifest blob with K — the path a CACHED copy takes, so that a cached
/// read and a fresh resolve decode identically, with what this tab holds for a manifest
/// whose head carries no read key.
#[wasm_bindgen]
pub async fn channel_open_blob(
    channel_key: &[u8],
    author: String,
    blob: String,
    app_key_hex: Option<String>,
) -> Result<String, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    pin_curator::open_channel_object(&holdings, &key, &blob, pin_channel::Kind::Manifest, &author)
        .await
        .map(|(json, _)| json)
        .map_err(je)
}

/// Open a sealed object of a given kind with K. The integration tier's fakes read the
/// channel's counts and words through this, so they check kind as the real fetches do.
#[wasm_bindgen]
pub fn channel_open(
    channel_key: &[u8],
    kind: &str,
    author: &str,
    blob: &str,
) -> Result<String, JsValue> {
    let kind = pin_channel::Kind::parse(kind)
        .ok_or_else(|| JsValue::from_str(&format!("unknown object kind {kind}")))?;
    let opened = pin_channel::open(
        &key32(channel_key)?,
        blob,
        kind,
        pin_channel::Signer::Author(author),
    )
    .map_err(je)?;
    String::from_utf8(opened.payload).map_err(|_| JsValue::from_str("payload is not UTF-8"))
}

/// Where a channel's conversations are (`pin_curator::locate_conversations`), as JSON
/// `{"url":…,"held":…}`, or `undefined` when nothing is published and nothing is held.
#[wasm_bindgen]
pub async fn channel_resolve_conversations_url(
    channel_key: &[u8],
    author: String,
    app_key_hex: Option<String>,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    let readers = eng.as_ref().map(|e| &e.readers);
    pin_curator::locate_conversations(&holdings, readers, &key, &author)
        .await
        .map_err(je)?
        .map(|at| {
            serde_json::to_string(&at).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
        })
        .transpose()
}

/// Download and open a channel's conversations at a URL already resolved for it.
#[wasm_bindgen]
pub async fn channel_fetch_conversations(
    channel_key: &[u8],
    author: String,
    item_url: String,
    app_key_hex: Option<String>,
) -> Result<String, JsValue> {
    fetch_object(
        channel_key,
        &author,
        &item_url,
        app_key_hex,
        pin_channel::Kind::Conversations,
    )
    .await
}

/// Download one of a channel's objects and open it with what this tab holds.
async fn fetch_object(
    channel_key: &[u8],
    author: &str,
    item_url: &str,
    app_key_hex: Option<String>,
    kind: pin_channel::Kind,
) -> Result<String, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    pin_curator::fetch_channel_object(&sia(), &holdings, &key, item_url, kind, author)
        .await
        .map(|(json, _, _)| json)
        .map_err(je)
}

/// Where a channel's tallies are (`pin_curator::locate_tallies`), as JSON `{"url":…,
/// "held":…}`, or `undefined` when nothing is published and nothing is held.
#[wasm_bindgen]
pub async fn channel_resolve_tallies_url(
    channel_key: &[u8],
    author: String,
    app_key_hex: Option<String>,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    let readers = eng.as_ref().map(|e| &e.readers);
    pin_curator::locate_tallies(&holdings, readers, &key, &author)
        .await
        .map_err(je)?
        .map(|at| {
            serde_json::to_string(&at).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
        })
        .transpose()
}

/// Download and open a channel's tallies at a URL already resolved for it. Returns the
/// subject-to-tally map as JSON.
#[wasm_bindgen]
pub async fn channel_fetch_tallies(
    channel_key: &[u8],
    author: String,
    item_url: String,
    app_key_hex: Option<String>,
) -> Result<String, JsValue> {
    fetch_object(
        channel_key,
        &author,
        &item_url,
        app_key_hex,
        pin_channel::Kind::Tallies,
    )
    .await
}

/// A channel's follower count from the head of its tallies at a URL already resolved for
/// it, or `undefined` when they carry none — every channel's but a private one's.
#[wasm_bindgen]
pub async fn channel_fetch_follower_count(
    channel_key: &[u8],
    author: String,
    item_url: String,
) -> Result<Option<u32>, JsValue> {
    let key = key32(channel_key)?;
    pin_channel::fetch_follower_count(
        &sia(),
        &key,
        &item_url,
        pin_channel::Signer::Author(&author),
    )
    .await
    .map(|n| n.map(saturate))
    .map_err(je)
}

/// Who follows a private channel, read from its published tallies and checked: the
/// follower list a member is shown, and what in it did not hold up. JSON, or `undefined`
/// when no tallies are published.
///
/// `viewer` is this identity's did when it follows the channel, so it expects to be listed.
#[wasm_bindgen]
pub async fn channel_audit_followers(
    channel_key: &[u8],
    author: String,
    app_key_hex: Option<String>,
    viewer: Option<String>,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(decode_app_key);
    let eng = engine().ok();
    let blobs = eng.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(eng.as_deref(), blobs.as_ref(), app_key.as_ref());
    let readers = eng.as_ref().map(|e| &e.readers);
    let audit = pin_curator::followers::audit_followers(
        &sia(),
        &holdings,
        readers,
        &key,
        &author,
        viewer.as_deref(),
    )
    .await
    .map_err(je)?;
    audit
        .map(|a| serde_json::to_string(&a).map_err(|e| JsValue::from_str(&format!("encode: {e}"))))
        .transpose()
}

/// A private channel's tallies as its author's Curator publishes them: a follow signed by
/// each of `follower_app_keys` (hex), folded, with the set beside the count. For the
/// integration tier, as `channel_seal` is — what it puts in a fake world is the real format.
#[wasm_bindgen]
pub fn fold_channel_follows(
    author: String,
    channel_id: String,
    follower_app_keys: Vec<String>,
    now: String,
) -> Result<String, JsValue> {
    let records = follower_app_keys
        .iter()
        .map(|hex| {
            let app_key = decode_app_key(hex)
                .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
            pin_engagement::Endorsement::sign_channel_follow(
                &pin_derive::did_dht_seed(&app_key),
                &author,
                &channel_id,
                &now,
            )
            .map_err(je)
        })
        .collect::<Result<Vec<_>, JsValue>>()?;
    let mut aggregate = pin_engagement::fold(&records, None, now).map_err(je)?;
    pin_engagement::publish_set(&mut aggregate, pin_engagement::KIND_FOLLOW, &records);
    serde_json::to_string(&serde_json::json!({ channel_id: aggregate }))
        .map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// The checks `channel_audit_followers` makes, over tallies already opened and the count
/// already read from their head. Pure: for the integration tier, whose fakes hold no
/// member's key to open a body with.
#[wasm_bindgen]
pub fn channel_check_followers(
    channel_id: String,
    head: Option<u32>,
    tallies_json: String,
    viewer: Option<String>,
) -> Result<String, JsValue> {
    let audit = pin_curator::followers::check_followers(
        &channel_id,
        head.map(u64::from),
        &tallies_json,
        viewer.as_deref(),
    )
    .map_err(je)?;
    serde_json::to_string(&audit).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

// --- manifest transforms -------------------------------------------------------
//
// The rules for changing a channel, reached from the browser. Manifests and items cross
// as JSON strings, which is the shape they already travel in everywhere else — sealed
// under K on Sia, cached in the doc — so nothing here invents a second encoding.
//
// Each takes `now` from the caller rather than reading a clock: `SystemTime::now()`
// panics on wasm32, and the timestamp has to be the one JavaScript would have written,
// because a manifest's `publishedAt` is compared as a string to decide which of two
// copies is newer.

fn manifest_in(json: &str) -> Result<pin_manifest::ChannelManifest, JsValue> {
    serde_json::from_str(json)
        .map_err(|e| JsValue::from_str(&format!("manifest is not readable: {e}")))
}

fn item_in(json: &str) -> Result<pin_manifest::ItemRef, JsValue> {
    serde_json::from_str(json).map_err(|e| JsValue::from_str(&format!("item is not readable: {e}")))
}

fn out<T: serde::Serialize>(value: &T) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Add a newly published item to the front of the channel.
#[wasm_bindgen]
pub fn manifest_append_item(
    manifest_json: &str,
    item_json: &str,
    now: &str,
) -> Result<String, JsValue> {
    let manifest =
        pin_manifest::append_item(&manifest_in(manifest_json)?, item_in(item_json)?, now);
    out(&manifest)
}

/// Circulate somebody else's post in this channel, as a reference to it.
#[wasm_bindgen]
pub fn manifest_add_repost(
    manifest_json: &str,
    repost_json: &str,
    now: &str,
) -> Result<String, JsValue> {
    let repost: pin_manifest::RepostRef = serde_json::from_str(repost_json)
        .map_err(|e| JsValue::from_str(&format!("repost is not readable: {e}")))?;
    out(&pin_manifest::add_repost(
        &manifest_in(manifest_json)?,
        repost,
        now,
    ))
}

/// Stop circulating something here. Nothing to reclaim: a portal never held bytes.
///
/// Takes the whole address as JSON rather than its parts as arguments, because the address
/// now has an optional part — which comment, if it is a comment — and a signature that grows
/// an argument per tier is one every call site has to be revisited for.
#[wasm_bindgen]
pub fn manifest_remove_repost(
    manifest_json: &str,
    address_json: &str,
    now: &str,
) -> Result<String, JsValue> {
    let address: pin_manifest::PortalAddress = serde_json::from_str(address_json)
        .map_err(|e| JsValue::from_str(&format!("portal address is not readable: {e}")))?;
    out(&pin_manifest::remove_repost(
        &manifest_in(manifest_json)?,
        &address,
        now,
    ))
}

/// Retract one item, returning the next manifest and the bytes nothing else references.
#[wasm_bindgen]
pub fn manifest_delete_item(
    manifest_json: &str,
    item_id: &str,
    protected_object_ids: Vec<String>,
    now: &str,
) -> Result<String, JsValue> {
    out(&pin_manifest::delete_item(
        &manifest_in(manifest_json)?,
        item_id,
        &protected_object_ids.into_iter().collect(),
        now,
    ))
}

/// Retract a single attachment, leaving the post and its other files in place.
#[wasm_bindgen]
pub fn manifest_remove_attachment(
    manifest_json: &str,
    item_id: &str,
    attachment_url: &str,
    protected_object_ids: Vec<String>,
    now: &str,
) -> Result<String, JsValue> {
    let rewritten = pin_manifest::remove_attachment(
        &manifest_in(manifest_json)?,
        item_id,
        attachment_url,
        &protected_object_ids.into_iter().collect(),
        now,
    )
    .map_err(je)?;
    out(&rewritten)
}

/// Replace an item's content, keeping its place in the channel's chronology.
#[wasm_bindgen]
pub fn manifest_edit_item(
    manifest_json: &str,
    old_item_id: &str,
    new_item_json: &str,
    removed_attachment_object_ids: Vec<String>,
    now: &str,
) -> Result<String, JsValue> {
    let rewritten = pin_manifest::edit_item(
        &manifest_in(manifest_json)?,
        old_item_id,
        item_in(new_item_json)?,
        &removed_attachment_object_ids,
        now,
    )
    .map_err(je)?;
    out(&rewritten)
}

/// Enumerate what a whole-channel retract leaves behind. `manifest_json` is empty when
/// the locator no longer resolves — a retract whose target is already gone still
/// succeeds, having nothing to enumerate.
#[wasm_bindgen]
pub fn manifest_enumerate_retract(
    manifest_json: &str,
    protected_object_ids: Vec<String>,
) -> Result<String, JsValue> {
    let manifest = if manifest_json.is_empty() {
        None
    } else {
        Some(manifest_in(manifest_json)?)
    };
    out(&pin_manifest::enumerate_retract(
        manifest.as_ref(),
        &protected_object_ids.into_iter().collect(),
    ))
}

/// Build the manifest a new channel starts life as.
///
/// Images arrive already stored, as references inside the args — storing bytes needs a
/// connected Sia session, and which one that is differs by platform, so it stays with the
/// caller and this stays a pure build.
#[wasm_bindgen]
pub fn manifest_create_channel(new_channel_json: &str, now: &str) -> Result<String, JsValue> {
    let new: pin_manifest::NewChannel = serde_json::from_str(new_channel_json)
        .map_err(|e| JsValue::from_str(&format!("new channel is not readable: {e}")))?;
    out(&pin_manifest::create_channel(new, now))
}

/// Apply a patch to a channel's details, reporting the images it left behind.
#[wasm_bindgen]
pub fn manifest_edit_channel(
    manifest_json: &str,
    patch_json: &str,
    now: &str,
) -> Result<String, JsValue> {
    let patch: pin_manifest::ChannelPatch = serde_json::from_str(patch_json)
        .map_err(|e| JsValue::from_str(&format!("channel patch is not readable: {e}")))?;
    out(&pin_manifest::edit_channel(
        &manifest_in(manifest_json)?,
        patch,
        now,
    ))
}

/// Shape an upload result and a draft into the item that goes in the manifest.
#[wasm_bindgen]
pub fn manifest_build_item(
    uploaded_json: &str,
    draft_json: &str,
    now: &str,
) -> Result<String, JsValue> {
    let uploaded: pin_manifest::UploadedItem = serde_json::from_str(uploaded_json)
        .map_err(|e| JsValue::from_str(&format!("upload result is not readable: {e}")))?;
    let draft: pin_manifest::ItemDraft = serde_json::from_str(draft_json)
        .map_err(|e| JsValue::from_str(&format!("draft is not readable: {e}")))?;
    out(&pin_manifest::build_item_ref(&uploaded, draft, now))
}

// --- the encrypted-blob envelope ----------------------------------------------
//
// Thin wrappers over `pin_crypto`, so the browser seals and opens blobs with the SAME
// code the Curator will — and, more to the point, with one definition of a format that
// live manifests on Sia are already written in. Web Crypto's AES-GCM used to be the
// implementation here; pin-crypto's tests decrypt a blob it produced, which is what
// makes swapping it out safe rather than hopeful.
//
// Keys arrive as bytes and are length-checked here: a JS caller can hand over any
// Uint8Array, and a 31-byte key should say so rather than fail somewhere in the cipher.

fn key32(key: &[u8]) -> Result<[u8; 32], JsValue> {
    key.try_into()
        .map_err(|_| JsValue::from_str(&format!("key must be 32 bytes; got {}", key.len())))
}

/// A channel's public identifier, derived from its key. Pin's own format (a truncated
/// SHA-256 in a specific base32 alphabet), so it is derived in one place rather than
/// independently on each side — two sides disagreeing would name the same channel
/// differently and never find each other's.
#[wasm_bindgen]
pub fn channel_id(channel_key: &[u8]) -> Result<String, JsValue> {
    Ok(pin_crypto::channel_id(&key32(channel_key)?))
}

/// Seal a UTF-8 string under a channel key, returning the base64 blob.
#[wasm_bindgen]
pub fn encrypt_for_channel(key: &[u8], plaintext: &str) -> Result<String, JsValue> {
    pin_crypto::encrypt(&key32(key)?, plaintext.as_bytes()).map_err(je)
}

/// Open a base64 blob sealed under a channel key. The plaintext is UTF-8 (a manifest's
/// JSON), so this returns it as a string.
#[wasm_bindgen]
pub fn decrypt_for_channel(key: &[u8], blob_b64: &str) -> Result<String, JsValue> {
    let bytes = pin_crypto::decrypt(&key32(key)?, blob_b64).map_err(je)?;
    String::from_utf8(bytes).map_err(|_| JsValue::from_str("decrypted blob is not valid UTF-8"))
}

/// Sia whole-doc snapshot encryption key.
#[wasm_bindgen]
pub fn derive_snapshot_key(app_key: &[u8]) -> Vec<u8> {
    pin_derive::snapshot_key(app_key).to_vec()
}

/// The collection holding publish state.
#[wasm_bindgen]
pub fn published_collection() -> String {
    pin_derive::PUBLISHED_COLLECTION.to_string()
}

/// The rkey for one channel's publish state — the spelling the keep-alive loop looks
/// under, so the frontend has to write it the same way.
#[wasm_bindgen]
pub fn published_channel_rkey(channel_id: &str) -> String {
    pin_derive::published_channel_rkey(channel_id)
}

// --- engagement -----------------------------------------------------------------
//
// All three of these are PURE — no session, no network — so this is the wasm engine on
// both platforms, the same way `core/crypto.ts` derives through it on desktop. Nothing
// forks, because nothing about signing a record differs by device.

// --- the chunked-TXT convention -------------------------------------------------
//
// A pointer longer than one TXT character-string is split across indexed records and
// rejoined on the way back. Exposed here because the convention CROSSES: the Curator's
// loops publish `_dir`, `_s` and the channel locators in Rust, and the frontend reads
// them — so a reader that could not rejoin what a writer split would be a silent data
// failure, not an untidiness. There was a second implementation in TypeScript and a third
// in the integration fake; this is the one both now call.

/// Split a value into indexed TXT records under a prefix.
#[wasm_bindgen]
pub fn pkarr_chunk_txt(prefix: &str, value: &str) -> Result<String, JsValue> {
    out(&pin_pkarr::chunk_txt(prefix, value))
}

/// Rejoin a value split under a prefix. Records arrive in any order and with
/// fully-qualified names (`_c0.<pubkey>`), which is how a resolve returns them. Anything
/// not matching the prefix is ignored, so an empty string means "nothing published here".
#[wasm_bindgen]
pub fn pkarr_rejoin_txt(records_json: &str, prefix: &str) -> Result<String, JsValue> {
    let records: Vec<pin_pkarr::TxtRecord> = serde_json::from_str(records_json)
        .map_err(|e| JsValue::from_str(&format!("decode records: {e}")))?;
    Ok(pin_pkarr::rejoin_txt(&records, prefix))
}

/// The record a visit makes of somebody from their packet and the directory blob it names,
/// as JSON, or `undefined` when the packet names no directory. For the integration tier's
/// fake visit, which does the reading and leaves the rule to Rust.
#[wasm_bindgen]
pub fn directory_record_from(
    records_json: &str,
    blob_json: &str,
    now_iso: &str,
) -> Result<Option<String>, JsValue> {
    let records: Vec<pin_pkarr::TxtRecord> = serde_json::from_str(records_json)
        .map_err(|e| JsValue::from_str(&format!("decode records: {e}")))?;
    let blob: serde_json::Value = serde_json::from_str(blob_json)
        .map_err(|e| JsValue::from_str(&format!("decode directory: {e}")))?;
    pin_curator::directory_record(&records, &blob, now_iso)
        .map(|record| serde_json::to_string(&record))
        .transpose()
        .map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// The sighting a channel visit leaves over the one held, as JSON, or `undefined` when it
/// would say nothing new. `manifest_json` when the visit read the channel, with
/// `conversations_json` when its conversations read too, each with the URL it was read from,
/// and `tallies_url` when its counts read; `profile_json` when only its profile could be;
/// `fresh` when the pointer named what was read now. For the integration tier's fake visit,
/// which does the reading and leaves the rule to Rust.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn channel_sighting_after(
    held_json: Option<String>,
    channel_key: &[u8],
    author: &str,
    own_did: &str,
    manifest_json: Option<String>,
    manifest_url: Option<String>,
    conversations_json: Option<String>,
    conversations_url: Option<String>,
    tallies_url: Option<String>,
    profile_json: Option<String>,
    now_iso: &str,
    fresh: bool,
) -> Result<Option<String>, JsValue> {
    let key = key32(channel_key)?;
    let decode =
        |what: &str, e: serde_json::Error| JsValue::from_str(&format!("decode {what}: {e}"));
    let held: Option<pin_curator::sightings::ChannelSighting> = held_json
        .map(|j| serde_json::from_str(&j).map_err(|e| decode("held", e)))
        .transpose()?;
    let manifest: Option<pin_manifest::ChannelManifest> = manifest_json
        .map(|j| serde_json::from_str(&j).map_err(|e| decode("manifest", e)))
        .transpose()?;
    let conversations: Option<std::collections::BTreeMap<String, pin_engagement::Conversation>> =
        conversations_json
            .map(|j| serde_json::from_str(&j).map_err(|e| decode("conversations", e)))
            .transpose()?;
    let profile: Option<serde_json::Value> = profile_json
        .map(|j| serde_json::from_str(&j).map_err(|e| decode("profile", e)))
        .transpose()?;
    let seen = match (&manifest, &profile) {
        (Some(manifest), _) => pin_curator::sightings::Seen::Manifest {
            manifest,
            manifest_url: manifest_url.as_deref(),
            conversations: conversations.as_ref(),
            conversations_url: conversations_url.as_deref(),
            tallies_url: tallies_url.as_deref(),
        },
        (None, Some(profile)) => pin_curator::sightings::Seen::Profile(profile),
        (None, None) => return Err(JsValue::from_str("a manifest or a profile is needed")),
    };
    pin_curator::sightings::sighting_after(
        held.as_ref(),
        seen,
        &key,
        author,
        own_did,
        now_iso,
        true,
        fresh,
    )
    .map(|s| serde_json::to_string(&s))
    .transpose()
    .map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// What a channel visit read that opened nothing comes to (`pin_curator::sightings::visit_miss`),
/// as JSON `{"gone": why | null, "sighting": … | null}`: why it is gone, if it is, as
/// `pin_curator::gone::Why` serializes, and the sighting it leaves over `held_json` when that
/// moved. `pointer` is `deleted`, `current`, `absent` or `unknown`; `directory` is `lists`,
/// `omits` or `notRead`. For the integration tier's fake visit, which does the reading and
/// leaves the rule to Rust.
#[wasm_bindgen]
pub fn channel_visit_miss(
    held_json: Option<String>,
    pointer: &str,
    directory: &str,
    object_missing: bool,
    now_iso: &str,
) -> Result<String, JsValue> {
    use pin_curator::gone::{DirectorySeen, PointerSeen, Verdict};
    let held: Option<pin_curator::sightings::ChannelSighting> = held_json
        .map(|j| serde_json::from_str(&j))
        .transpose()
        .map_err(|e| JsValue::from_str(&format!("decode held: {e}")))?;
    let pointer = match pointer {
        "deleted" => PointerSeen::Deleted,
        "current" => PointerSeen::Current,
        "absent" => PointerSeen::Absent,
        "unknown" => PointerSeen::Unknown,
        other => return Err(JsValue::from_str(&format!("unknown pointer {other}"))),
    };
    let directory = match directory {
        "lists" => DirectorySeen::Lists,
        "omits" => DirectorySeen::Omits,
        "notRead" => DirectorySeen::NotRead,
        other => return Err(JsValue::from_str(&format!("unknown directory {other}"))),
    };
    let now = pin_curator::iso_secs(now_iso).unwrap_or(0);
    let (verdict, moved) =
        pin_curator::sightings::visit_miss(held.as_ref(), pointer, directory, object_missing, now);
    let gone = match verdict {
        Verdict::Gone(why) => serde_json::to_value(why).ok(),
        _ => None,
    };
    Ok(serde_json::json!({ "gone": gone, "sighting": moved }).to_string())
}

/// The person sighting a profile visit leaves over the one held, as JSON, or `undefined`
/// when it would say nothing new. For the integration tier's fake visit.
#[wasm_bindgen]
pub fn person_sighting_after(
    held_json: Option<String>,
    now_iso: &str,
) -> Result<Option<String>, JsValue> {
    let held: Option<pin_curator::sightings::PersonSighting> = held_json
        .map(|j| serde_json::from_str(&j))
        .transpose()
        .map_err(|e| JsValue::from_str(&format!("decode held: {e}")))?;
    pin_curator::sightings::person_sighting_after(held.as_ref(), now_iso)
        .map(|s| serde_json::to_string(&s))
        .transpose()
        .map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// The collection holding what this identity has looked at.
#[wasm_bindgen]
pub fn sighting_collection() -> String {
    pin_derive::SIGHTING_COLLECTION.to_string()
}

/// A channel's sighting rkey, from Rust so the frontend reads where the Curator writes.
#[wasm_bindgen]
pub fn sighting_channel_rkey(channel_id: &str) -> String {
    pin_derive::sighting_channel_rkey(channel_id)
}

/// A person's sighting rkey.
#[wasm_bindgen]
pub fn sighting_person_rkey(did: &str) -> String {
    pin_derive::sighting_person_rkey(did)
}

/// The collection this identity's own endorsements live in.
#[wasm_bindgen]
pub fn endorse_collection() -> String {
    pin_derive::ENDORSE_COLLECTION.to_string()
}

/// The collection where counts are cached for reading.
#[wasm_bindgen]
pub fn tally_collection() -> String {
    pin_derive::TALLY_COLLECTION.to_string()
}

/// Where one subject's count is cached. From Rust because the Curator's loops write
/// these records and the frontend reads them: an address spelled twice would have one
/// side writing where the other never looks, silently.
#[wasm_bindgen]
pub fn tally_rkey(channel_id: &str, subject: &str) -> String {
    pin_derive::tally_rkey(channel_id, subject)
}

/// The collection where a subject's conversation is cached for reading.
#[wasm_bindgen]
pub fn thread_collection() -> String {
    pin_derive::THREAD_COLLECTION.to_string()
}

/// The collection holding what this identity knows about other identities — their
/// profile, where to reach them, the channels they advertise and who they point at.
///
/// The rkey is the other identity's `did:dht` verbatim, so there is no builder to spell
/// twice. The collection name still comes from Rust for the reason `tally_rkey` does: the
/// crawl writes these records and the frontend reads them, and an address spelled twice
/// would have one side writing where the other never looks.
#[wasm_bindgen]
pub fn directory_collection() -> String {
    pin_derive::DIRECTORY_COLLECTION.to_string()
}

/// The collection the pull loop keeps its per-channel marks in.
#[wasm_bindgen]
pub fn pull_collection() -> String {
    pin_derive::PULL_COLLECTION.to_string()
}

/// Why a channel this identity reads is gone, from its pull mark's bytes, as
/// `pin_curator::gone::Why` serializes (`deleted`, `unadvertised`, `unpublished`,
/// `objectMissing`); `undefined` when the mark carries no verdict.
#[wasm_bindgen]
pub fn pull_mark_gone(mark: &[u8]) -> Option<String> {
    let why = pin_curator::gone_in_pull_mark(mark)?;
    serde_json::to_value(why).ok()?.as_str().map(str::to_string)
}

/// Who the crawl should read next, in order.
///
/// Exported so the decision can be exercised over whole synthetic graphs rather than only
/// over hand-built cases: the frontier grows as records are recorded, so the questions
/// worth answering about it — does coverage converge, how many passes does a budget need,
/// does anybody starve — are about many passes rather than one call. This is the REAL
/// function the loop runs, not a copy of its rules in another language, which is the only
/// way the answers say anything about what ships.
///
/// `held` is `{did: [dids they point at]}` — the edges alone, since that is all the order
/// depends on. `r0` is this identity's own graph, excluded from the result because the
/// engagement crawl reads exactly that set already. `first_json` is who is read ahead of it.
#[wasm_bindgen]
pub fn discovery_frontier(
    r0_json: &str,
    held_json: &str,
    first_json: &str,
) -> Result<String, JsValue> {
    let r0: std::collections::BTreeSet<String> =
        serde_json::from_str(r0_json).map_err(|e| JsValue::from_str(&format!("r0: {e}")))?;
    let held: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_str(held_json).map_err(|e| JsValue::from_str(&format!("held: {e}")))?;
    let first: std::collections::BTreeSet<String> =
        serde_json::from_str(first_json).map_err(|e| JsValue::from_str(&format!("first: {e}")))?;

    let candidates = pin_curator::frontier(&r0, &held, &first);
    serde_json::to_string(&candidates).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// The channels this identity reads: its watches, plus each followed person's profile feed.
///
/// The real function the pull loop and the channel-doc sync run, so the feed cannot come to
/// disagree with what the Curator keeps cached. `settings_json` is the frontend's settings
/// shape; `held_json` is `{did: DirectoryRecord}` for the followed people a record is held
/// for, and anyone missing from it comes back in `unsettled`.
#[wasm_bindgen]
pub fn reading_channels(settings_json: &str, held_json: &str) -> Result<String, JsValue> {
    pin_curator::reading_json(settings_json, held_json).map_err(|e| JsValue::from_str(&e))
}

/// Everyone the mention picker can offer, ranked with the people in `context` first — see
/// `pin_curator::people`. As JSON, a list of `MentionCandidate`.
#[wasm_bindgen]
pub async fn mention_candidates(
    app_key_hex: String,
    context: Vec<String>,
) -> Result<String, JsValue> {
    let eng = engine()?;
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let people = pin_curator::people::mention_candidates(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &app_key,
        &context,
    )
    .await
    .map_err(je)?;
    serde_json::to_string(&people).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// One page of this identity's Activity, newest first, as JSON (`ActivityPage`): the items
/// from `offset`, at most `limit` of them, and the total and unread counts across the whole
/// list. A `limit` of zero answers the counts alone.
#[wasm_bindgen]
pub async fn activity_page(
    app_key_hex: String,
    offset: u32,
    limit: u32,
) -> Result<String, JsValue> {
    let eng = engine()?;
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    let own_did = format!(
        "did:dht:{}",
        pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key))
            .map_err(|e| JsValue::from_str(&e))?
    );
    let page = pin_curator::activity::activity_page(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &own_did,
        offset as usize,
        limit as usize,
    )
    .await
    .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&page).map_err(je)
}

/// The collections Activity is derived from, as a JSON array — what a page watches to
/// know when to read itself again. From Rust so the list cannot drift from what
/// `activity_page` reads.
#[wasm_bindgen]
pub fn activity_collections() -> String {
    serde_json::json!([
        pin_derive::ENGAGEMENT_LOG_COLLECTION,
        pin_derive::COMMENT_LOG_COLLECTION,
        pin_derive::MENTION_COLLECTION,
        pin_derive::RECEIPT_COLLECTION,
        pin_derive::SEEN_COLLECTION,
        // A mute or block moves the list without moving any of the records above.
        pin_derive::BLOCK_COLLECTION,
        pin_derive::MUTE_PERSON_COLLECTION,
        pin_derive::MUTE_CHANNEL_COLLECTION,
    ])
    .to_string()
}

/// Everything this identity has muted and blocked, as JSON (`Moderation`).
#[wasm_bindgen]
pub async fn moderation_read() -> Result<String, JsValue> {
    let eng = engine()?;
    let held = pin_curator::moderation::read_moderation(&eng.doc, &eng.blobs, eng.author_id)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&held).map_err(je)
}

/// Put `id` on the moderation list named `list` (`block`, `mute-person`, `mute-channel`)
/// or take it off, as of `at`. Answers whether anything was written.
#[wasm_bindgen]
pub async fn moderation_set(
    list: String,
    id: String,
    on: bool,
    at: String,
) -> Result<bool, JsValue> {
    let eng = engine()?;
    pin_curator::moderation::set(&eng.doc, &eng.blobs, eng.author_id, &list, &id, on, &at)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Block `did` as of `at`, with `undo_json` (a `pin_curator::moderation::Undo`) recording
/// what the block took away. Answers whether anything was written: a block already standing
/// keeps the moment and the record it was made with.
#[wasm_bindgen]
pub async fn moderation_block(did: String, at: String, undo_json: String) -> Result<bool, JsValue> {
    let eng = engine()?;
    let undo: pin_curator::moderation::Undo = serde_json::from_str(&undo_json).map_err(je)?;
    pin_curator::moderation::block(&eng.doc, &eng.blobs, eng.author_id, &did, &at, &undo)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// The collections the moderation lists live in, as a JSON array.
#[wasm_bindgen]
pub fn moderation_collections() -> String {
    serde_json::json!(pin_curator::moderation::COLLECTIONS).to_string()
}

/// Mark what a page of Activity showed as seen. `items_json` is that page's items, as
/// `activity_page` gave them. Answers how many per-instance marks moved.
#[wasm_bindgen]
pub async fn activity_mark_shown(items_json: String) -> Result<u32, JsValue> {
    let eng = engine()?;
    pin_curator::activity::mark_shown(&eng.doc, &eng.blobs, eng.author_id, &items_json)
        .await
        .map(|n| n as u32)
        .map_err(|e| JsValue::from_str(&e))
}

/// Seat a person in one of this identity's members-only channels and seal their invitation,
/// answering with the seating as JSON. `enc_key_b64` is the encryption key their directory
/// publishes. A person already in is answered with the seating they have.
#[wasm_bindgen]
pub async fn members_invite(
    app_key_hex: String,
    channel_key: &[u8],
    did: String,
    enc_key_b64: String,
    now_iso: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    let enc_key: [u8; 32] = pin_crypto::b64_decode(&enc_key_b64)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| JsValue::from_str("encryption key must be 32 bytes of base64"))?;
    let eng = engine()?;
    let seat = pin_curator::members::invite(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &app_key,
        &key,
        &did,
        &enc_key,
        &now_iso,
        &eng.asks,
    )
    .await
    .map_err(je)?;
    serde_json::to_string(&seat).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Take a person out of one of this identity's members-only channels, answering with how
/// many of their seatings were standing.
#[wasm_bindgen]
pub async fn members_remove(
    channel_id: String,
    did: String,
    now_iso: String,
) -> Result<usize, JsValue> {
    let eng = engine()?;
    pin_curator::members::remove(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &channel_id,
        &did,
        &now_iso,
        &eng.asks,
    )
    .await
    .map_err(je)
}

/// The collection a channel's roster lives in. From Rust so the frontend reads where the
/// Curator writes.
#[wasm_bindgen]
pub fn members_collection() -> String {
    pin_derive::MEMBERS_COLLECTION.to_string()
}

/// Ask to read a private channel, or withdraw the request, as this identity — answering
/// with the signed request as JSON. The Curator's deliver loop knocks it to `author`.
#[wasm_bindgen]
pub async fn access_request(
    app_key_hex: String,
    channel_key: &[u8],
    author: String,
    withdrawn: bool,
    now_iso: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    let eng = engine()?;
    let request = pin_curator::access::request_access(
        &eng.doc,
        eng.author_id,
        &app_key,
        &key,
        &author,
        withdrawn,
        &now_iso,
        &eng.asks,
    )
    .await
    .map_err(je)?;
    serde_json::to_string(&request).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Approve a standing request to read one of this identity's private channels, seating its
/// asker. Answers with the seating as JSON.
#[wasm_bindgen]
pub async fn access_approve(
    app_key_hex: String,
    channel_key: &[u8],
    did: String,
    now_iso: String,
) -> Result<String, JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let key = key32(channel_key)?;
    let eng = engine()?;
    let seat = pin_curator::access::approve(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &app_key,
        &key,
        &did,
        &now_iso,
        &eng.asks,
    )
    .await
    .map_err(je)?;
    serde_json::to_string(&seat).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Deny a standing request to read one of this identity's private channels.
#[wasm_bindgen]
pub async fn access_deny(
    app_key_hex: String,
    channel_id: String,
    did: String,
) -> Result<(), JsValue> {
    let app_key = decode_app_key(&app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key must be 64 hex chars"))?;
    let eng = engine()?;
    pin_curator::access::deny(
        &eng.doc,
        &eng.blobs,
        eng.author_id,
        &app_key,
        &channel_id,
        &did,
        &eng.asks,
    )
    .await
    .map_err(je)
}

/// The collection the author's answers to requests live in.
#[wasm_bindgen]
pub fn join_decision_collection() -> String {
    pin_derive::JOIN_DECISION_COLLECTION.to_string()
}

/// The collection recording which of this identity's requests were turned down.
#[wasm_bindgen]
pub fn join_denied_collection() -> String {
    pin_derive::JOIN_DENIED_COLLECTION.to_string()
}

/// The collection this identity's own requests to read private channels live in.
#[wasm_bindgen]
pub fn join_request_collection() -> String {
    pin_derive::JOIN_REQUEST_COLLECTION.to_string()
}

/// The collection the requests to read this identity's private channels live in.
#[wasm_bindgen]
pub fn join_inbox_collection() -> String {
    pin_derive::JOIN_INBOX_COLLECTION.to_string()
}

/// The collection this identity's memberships live in.
#[wasm_bindgen]
pub fn membership_collection() -> String {
    pin_derive::MEMBERSHIP_COLLECTION.to_string()
}

/// The collection the content keys this identity climbed to live in, one per channel and
/// epoch. A write here is a members-only channel becoming readable.
#[wasm_bindgen]
pub fn content_key_collection() -> String {
    pin_derive::CONTENT_KEY_COLLECTION.to_string()
}

/// Where one subject's conversation is cached. From Rust for the reason `tally_rkey` is:
/// the Curator's loops write these records and the frontend reads them, and an address
/// spelled twice would have one side writing where the other never looks.
#[wasm_bindgen]
pub fn thread_rkey(channel_id: &str, subject: &str) -> String {
    pin_derive::thread_rkey(channel_id, subject)
}

/// The collection holding the comments this identity has written.
#[wasm_bindgen]
pub fn comment_collection() -> String {
    pin_derive::COMMENT_COLLECTION.to_string()
}

/// Where one of this identity's own comments lives, by the subject it is about and its own
/// id.
#[wasm_bindgen]
pub fn comment_rkey(subject: &str, comment_id: &str) -> String {
    pin_derive::comment_rkey(subject, comment_id)
}

/// The collection naming the Sia objects a comment's files were uploaded as.
///
/// Written here, swept by the Curator: the composer is where the bytes go up and so is the
/// only place that learns the object ids, and reclaiming them is credential-bound work that
/// belongs with the rest of the Curator's housekeeping.
#[wasm_bindgen]
pub fn comment_files_collection() -> String {
    pin_derive::COMMENT_FILES_COLLECTION.to_string()
}

/// The collection saying which of this identity's comments get published sealed.
///
/// Written here and read by the publish loop, which is why the name comes from Rust: the
/// composer knows the subject channel's visibility and the loop knows how to seal, and a
/// collection spelled twice would have one side marking where the other never looks.
#[wasm_bindgen]
pub fn comment_seal_collection() -> String {
    pin_derive::COMMENT_SEAL_COLLECTION.to_string()
}

/// A comment's own identity: a hash over who wrote it and when.
///
/// Derived from the record rather than from where a host publishes it, so nobody can
/// reassign it and orphan the engagement on it. Exposed because the frontend addresses a
/// comment it just wrote and has to reach the same address the Curator will.
#[wasm_bindgen]
pub fn comment_subject(actor: &str, created_at: &str) -> String {
    pin_crypto::comment_subject(actor, created_at)
}

/// The subject an endorsement of this item names — the hash a count is keyed by, so a
/// reader can find the aggregate for something it is displaying.
///
/// `attachment` names one of the post's attachments by its content hash, in which case
/// the subject is that FILE's rather than the post's. Its count is separate on purpose:
/// keeping an attachment alive is not keeping the post alive, and counting a partial
/// custodian as a full one would overstate the redundancy the number reports.
#[wasm_bindgen]
pub fn engagement_subject(
    channel_id: &str,
    published_at: &str,
    attachment: Option<String>,
) -> String {
    subject_for(channel_id, published_at, attachment.as_deref())
}

fn subject_for(channel_id: &str, published_at: &str, attachment: Option<&str>) -> String {
    match attachment {
        Some(hash) => pin_crypto::attachment_subject(channel_id, published_at, hash),
        None => pin_crypto::engagement_subject(channel_id, published_at),
    }
}

/// Whether an endorsement holds up: signed by the identity it claims, and consistent
/// with any coordinates it carries.
///
/// Exposed so nothing verifies a record twice. Anything that displays a count from
/// records it did not write is asserting they are real, and a second implementation of
/// that check is a second chance to accept a forgery.
#[wasm_bindgen]
pub fn endorsement_verify(record_json: &str) -> Result<(), JsValue> {
    let record: pin_engagement::Endorsement = serde_json::from_str(record_json)
        .map_err(|e| JsValue::from_str(&format!("decode endorsement: {e}")))?;
    record.verify().map_err(|e| JsValue::from_str(&e))
}

/// Where one endorsement lives. Needed on its own as well as from `sign_endorsement`,
/// because withdrawing one addresses the record without producing another.
#[wasm_bindgen]
pub fn endorse_rkey(
    kind: &str,
    channel_id: &str,
    published_at: &str,
    attachment: Option<String>,
) -> String {
    pin_derive::endorse_rkey(
        kind,
        &subject_for(channel_id, published_at, attachment.as_deref()),
    )
}

/// Where this identity's follow of one subject lives — a channelID or a did.
///
/// From Rust because the Curator is the only writer of these records and the frontend only
/// reads one, to tell whether a published count can have seen it yet; a second spelling of
/// the key would have it looking where nothing is ever written.
#[wasm_bindgen]
pub fn follow_rkey(subject: &str) -> String {
    pin_derive::endorse_rkey(pin_engagement::KIND_FOLLOW, subject)
}

/// Where this identity's own person-follow tally lives in its main doc. From Rust because
/// the engagement loop writes it and a profile page reads it.
#[wasm_bindgen]
pub fn person_tally_collection() -> String {
    pin_derive::PERSON_TALLY_COLLECTION.to_string()
}

/// The one record in `person_tally_collection`.
#[wasm_bindgen]
pub fn person_tally_rkey() -> String {
    pin_derive::PERSON_TALLY_RKEY.to_string()
}

/// Where one endorsement of a COMMENT lives.
///
/// Its own entry point because a comment's subject comes from a different derivation: a
/// post's is over `(channelID, publishedAt)`, a comment's is over `(actor, createdAt)`. The
/// kind and the keyspace are identical, so only the subject differs.
#[wasm_bindgen]
pub fn endorse_comment_rkey(kind: &str, actor: &str, created_at: &str) -> String {
    pin_derive::endorse_rkey(kind, &pin_crypto::comment_subject(actor, created_at))
}

/// The longest body a comment may carry, in bytes. Exposed so a composer can say no before
/// somebody writes past it, rather than failing at the signature.
#[wasm_bindgen]
pub fn max_comment_bytes() -> usize {
    pin_engagement::MAX_BODY_BYTES
}

/// How many files a comment may carry. Exposed for the same reason: a composer that let
/// somebody pick a fifth would fail them at the signature, having already uploaded it.
#[wasm_bindgen]
pub fn max_comment_attachments() -> usize {
    pin_engagement::MAX_COMMENT_ATTACHMENTS
}

/// The rkey for the settings snapshot's publish state. Same contract as above: the
/// frontend writes it when it snapshots, the keep-alive loop reads it to know which
/// pointer to republish.
#[wasm_bindgen]
pub fn published_settings_rkey() -> String {
    pin_derive::PUBLISHED_SETTINGS_RKEY.to_string()
}

/// The collection holding what this identity keeps — one record per pin.
#[wasm_bindgen]
pub fn pinned_collection() -> String {
    pin_derive::PINNED_COLLECTION.to_string()
}

/// The rkey for one pin, from the logical item it keeps. The Curator's repack reads
/// these to learn what's in this identity's scope, so the spelling is shared.
#[wasm_bindgen]
pub fn pinned_rkey(channel_id: &str, published_at: &str) -> String {
    pin_derive::pinned_rkey(channel_id, published_at)
}

/// Pin-record encryption key.
#[wasm_bindgen]
pub fn derive_pinned_key(app_key: &[u8]) -> Vec<u8> {
    pin_derive::pinned_key(app_key).to_vec()
}

/// The TXT prefix the settings locator's pointer is chunked under. Read from here
/// rather than spelled again in TypeScript, because the frontend publishes this record
/// and the Curator republishes it — and a mismatch writes the pointer somewhere no
/// reader looks, which recovery cannot tell apart from having no settings at all.
#[wasm_bindgen]
pub fn settings_pointer_prefix() -> String {
    pin_derive::SETTINGS_POINTER_PREFIX.to_string()
}

/// Whether an object's Sia metadata says it is one of this identity's settings
/// snapshots.
///
/// The Curator writes the tag and the frontend's restore reads it, so this is the
/// reader itself rather than the value it matches on — a field name is as load-bearing
/// as its value, and a second spelling in TypeScript would not error, it would simply
/// stop finding snapshots. See `pin_derive::is_snapshot_tag`.
#[wasm_bindgen]
pub fn is_snapshot_tag(metadata: &str) -> bool {
    pin_derive::is_snapshot_tag(metadata)
}

/// Publish-state encryption key.
#[wasm_bindgen]
pub fn derive_published_key(app_key: &[u8]) -> Vec<u8> {
    pin_derive::published_key(app_key).to_vec()
}

/// The identity's did:dht ed25519 seed — the same value `identity.rs` derives.
#[wasm_bindgen]
pub fn derive_did_dht_seed(app_key: &[u8]) -> Vec<u8> {
    pin_derive::did_dht_seed(app_key).to_vec()
}

/// A channel's pkarr locator seed, from its channel key K.
#[wasm_bindgen]
pub fn derive_channel_locator_seed(channel_key: &[u8]) -> Vec<u8> {
    pin_derive::channel_locator_seed(channel_key).to_vec()
}

/// A channel's iroh-docs namespace seed (AppKey-derived — the write capability stays
/// with the author).
#[wasm_bindgen]
pub fn derive_channel_doc_seed(app_key: &[u8], channel_id: &str) -> Vec<u8> {
    pin_derive::channel_doc_seed(app_key, channel_id).to_vec()
}

/// The pkarr seed for a channel's read-DocTicket record, from its content key C.
#[wasm_bindgen]
pub fn derive_channel_doc_ticket_seed(content_key: &[u8]) -> Vec<u8> {
    pin_derive::channel_doc_ticket_seed(content_key).to_vec()
}

/// The pkarr seed for your settings-snapshot pointer.
#[wasm_bindgen]
pub fn derive_settings_locator_seed(app_key: &[u8]) -> Vec<u8> {
    pin_derive::settings_locator_seed(app_key).to_vec()
}

/// The pkarr seed for your instance-rendezvous directory.
#[wasm_bindgen]
pub fn derive_rendezvous_seed(app_key: &[u8]) -> Vec<u8> {
    pin_derive::rendezvous_seed(app_key).to_vec()
}

/// The pkarr seed for one instance's rendezvous entry.
#[wasm_bindgen]
pub fn derive_rendezvous_instance_seed(rendezvous_seed: &[u8], instance_id: &str) -> Vec<u8> {
    pin_derive::rendezvous_instance_seed(rendezvous_seed, instance_id).to_vec()
}

// --- pkarr: the signed, identity-keyed pointers -------------------------------
//
// Wrappers over `pin_pkarr`, which the native Curator also uses — so the packet shape,
// TTL and retry posture are one definition, and only the transport differs by target
// (public relays here, since a browser can't send UDP; the Mainline DHT natively).
//
// Records cross as a JSON array of {name, value} rather than through a typed binding:
// it's a handful of small strings on an infrequent call, and it keeps this seam free of
// an extra serde-to-JS dependency.

/// The z-base32 public key for a 32-byte seed — the key a resolver looks up.
#[wasm_bindgen]
pub fn pkarr_public_key(seed: &[u8]) -> Result<String, JsValue> {
    pin_pkarr::public_key_from_seed(seed).map_err(|e| JsValue::from_str(&e))
}

/// Publish TXT records signed by the key derived from `seed`, replacing whatever that
/// key previously pointed at. Takes seconds (DHT store latency); call in the background.
#[wasm_bindgen]
pub async fn pkarr_publish(seed: Vec<u8>, records_json: String) -> Result<(), JsValue> {
    let records: Vec<pin_pkarr::TxtRecord> = serde_json::from_str(&records_json)
        .map_err(|e| JsValue::from_str(&format!("records: {e}")))?;
    pin_pkarr::publish(&seed, &records)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Resolve a `did:dht:<key>` (or bare key) to its current TXT records, as JSON. An
/// empty array means a relay answered that nothing is published — an ordinary outcome.
/// No relay answering rejects: that says nothing about the key.
#[wasm_bindgen]
pub async fn pkarr_resolve(key: String) -> Result<String, JsValue> {
    let records = pin_pkarr::lookup_records(&key)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&records).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

// --- Sia: bytes, custody and the connect flow ---------------------------------
//
// Wrappers over `pin_sia`, which the desktop backend also uses — so the connect
// typestate, the pinned-objects walk and the descriptor shapes are one definition
// rather than a TypeScript copy and a Rust copy kept in step by comment.
//
// Structured results cross as JSON, matching the pkarr seam above: the descriptors
// already derive `Serialize`, and their `slabs` field reuses the SDK's own type,
// whose serde emits byte-for-byte the shape the frontend's `Slab` interface expects.
// Raw bytes cross as `Vec<u8>` (an ArrayBuffer in JS), never base64.

// `Arc` rather than `Rc` even though this is single-threaded: the shared pull loop
// takes an `Arc<Session>` so that natively the same type can cross a thread, and one
// session type keeps that crate free of a target-conditional signature. Atomic
// refcounting on a single thread is uncontended and costs nothing worth naming.
thread_local! {
    static SIA: RefCell<Option<Arc<pin_sia::Session>>> = const { RefCell::new(None) };
}

/// The session, created on first use.
///
/// Unlike the doc engine there is no "call open first" precondition: a `Session` is
/// inert until connected, and every operation below already reports the
/// not-connected case, so lazily minting one keeps the auth screens free of an
/// initialization step whose only job would be to fail later anyway.
fn sia() -> Arc<pin_sia::Session> {
    SIA.with(|s| {
        let mut slot = s.borrow_mut();
        if slot.is_none() {
            *slot = Some(Arc::new(pin_sia::Session::new()));
        }
        slot.clone().expect("session just created")
    })
}

/// Bridge a JS callback into the shard-progress hook, so upload progress bars keep
/// working across this boundary. A throwing callback is swallowed: it drives a
/// progress bar, and letting it abort an upload in flight would be a poor trade.
fn shard_callback(f: Option<js_sys::Function>) -> Option<pin_sia::ShardCallback> {
    f.map(|f| -> pin_sia::ShardCallback {
        std::sync::Arc::new(move || {
            let _ = f.call0(&JsValue::NULL);
        })
    })
}

// -- connect flow --------------------------------------------------------------

/// Restore a session from a stored AppKey. `false` means the indexer does not
/// recognise it — approval revoked, or never registered — which sends the user back
/// to the welcome screen rather than being an error worth reporting.
#[wasm_bindgen]
pub async fn sia_connect(app_key_hex: String, indexer_url: String) -> Result<bool, JsValue> {
    sia()
        .connect(&app_key_hex, &indexer_url)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Begin a connection and return the URL the user approves at.
#[wasm_bindgen]
pub async fn sia_request_connection(indexer_url: String) -> Result<String, JsValue> {
    sia()
        .request_connection(&indexer_url)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Block until the user approves at the indexer.
///
/// One long call that polls internally until approval or expiry, rather than
/// something to re-drive from a timer. Safe to invoke twice (React strict mode mounts
/// effects twice); the second call sees an already-approved request and returns.
#[wasm_bindgen]
pub async fn sia_wait_for_approval() -> Result<(), JsValue> {
    sia()
        .wait_for_approval()
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Whether the Sia account just approved with already has a Pin account.
#[wasm_bindgen]
pub async fn sia_reconnecting() -> Result<bool, JsValue> {
    sia()
        .reconnecting()
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Whether a phrase is that existing account's. Registers nothing.
#[wasm_bindgen]
pub async fn sia_matches_existing_app_key(mnemonic: String) -> Result<bool, JsValue> {
    sia()
        .matches_existing_app_key(&mnemonic)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// Finish registration with the recovery phrase; returns the AppKey hex to persist.
#[wasm_bindgen]
pub async fn sia_register(mnemonic: String) -> Result<String, JsValue> {
    sia()
        .register(&mnemonic)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

#[wasm_bindgen]
pub async fn sia_is_connected() -> bool {
    sia().is_connected().await
}

#[wasm_bindgen]
pub async fn sia_app_key_hex() -> Option<String> {
    sia().app_key_hex().await
}

#[wasm_bindgen]
pub fn sia_generate_recovery_phrase() -> String {
    pin_sia::generate_recovery_phrase()
}

/// The public key for an AppKey, as `ed25519:<hex>`.
///
/// Pure, so the client can capture it at construction — the accessor that reads it
/// is synchronous, and the value is stamped into every published channel manifest.
#[wasm_bindgen]
pub fn sia_public_key(app_key_hex: &str) -> Result<String, JsValue> {
    let app_key = pin_derive::decode_app_key(app_key_hex)
        .ok_or_else(|| JsValue::from_str("app key hex must be 32 bytes (64 hex chars)"))?;
    Ok(pin_sia::public_key(&app_key))
}

/// `Ok` for a well-formed phrase; the error carries why, for inline validation.
#[wasm_bindgen]
pub fn sia_validate_recovery_phrase(phrase: &str) -> Result<(), JsValue> {
    pin_sia::validate_recovery_phrase(phrase)
        .map_err(|e| JsValue::from_str(&format!("recovery phrase: {e}")))
}

// -- byte I/O ------------------------------------------------------------------

#[wasm_bindgen]
pub async fn sia_upload_item(
    bytes: Vec<u8>,
    on_shard: Option<js_sys::Function>,
) -> Result<String, JsValue> {
    let uploaded = sia()
        .upload_item(bytes, None, shard_callback(on_shard))
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&uploaded).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// Bin-pack several objects into shared slabs, preserving input order.
///
/// Takes a JS array of `Uint8Array` rather than a framed blob: framing exists on the
/// desktop only because a raw IPC body is a single blob, which is not a constraint
/// here.
#[wasm_bindgen]
pub async fn sia_upload_items_packed(
    items: js_sys::Array,
    on_shard: Option<js_sys::Function>,
) -> Result<String, JsValue> {
    let mut buffers = Vec::with_capacity(items.length() as usize);
    for value in items.iter() {
        let bytes = value
            .dyn_into::<js_sys::Uint8Array>()
            .map_err(|_| JsValue::from_str("packed upload expects an array of Uint8Array"))?;
        buffers.push(bytes.to_vec());
    }
    let uploaded = sia()
        .upload_items_packed(buffers, shard_callback(on_shard))
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&uploaded).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

#[wasm_bindgen]
pub async fn sia_download_item(url: String) -> Result<Vec<u8>, JsValue> {
    sia()
        .download_item(&url)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

/// One object's bytes by id, for an object this identity holds — the read that needs no
/// published pointer. Errors rather than answering when it cannot be fetched.
#[wasm_bindgen]
pub async fn sia_download_object_by_id(id: String) -> Result<Vec<u8>, JsValue> {
    sia()
        .download_object_by_id(&id)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

// -- custody -------------------------------------------------------------------

#[wasm_bindgen]
pub async fn sia_pin_from_share_url(url: String) -> Result<String, JsValue> {
    sia()
        .pin_from_share_url(&url)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

#[wasm_bindgen]
pub async fn sia_resolve_object_id(url: String) -> Result<String, JsValue> {
    sia()
        .resolve_object_id(&url)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

#[wasm_bindgen]
pub async fn sia_delete_object(id: String) -> Result<(), JsValue> {
    sia()
        .delete_object(&id)
        .await
        .map_err(|e| JsValue::from_str(&e))
}

#[wasm_bindgen]
pub async fn sia_prune_slabs() -> Result<(), JsValue> {
    sia().prune_slabs().await.map_err(|e| JsValue::from_str(&e))
}

// -- accounting ----------------------------------------------------------------

#[wasm_bindgen]
pub async fn sia_account_snapshot() -> Result<String, JsValue> {
    let snapshot = sia()
        .account_snapshot()
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&snapshot).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

#[wasm_bindgen]
pub async fn sia_list_pinned_objects() -> Result<String, JsValue> {
    let objects = sia()
        .list_pinned_objects()
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    serde_json::to_string(&objects).map_err(|e| JsValue::from_str(&format!("encode: {e}")))
}

/// One object's slabs by id, as JSON. `None` when it is not in scope — a normal
/// answer (repack asks about references that may already be gone), not an error.
#[wasm_bindgen]
pub async fn sia_get_object_slabs(id: String) -> Result<Option<String>, JsValue> {
    let found = sia()
        .get_object_slabs(&id)
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    match found {
        Some(info) => serde_json::to_string(&info)
            .map(Some)
            .map_err(|e| JsValue::from_str(&format!("encode: {e}"))),
        None => Ok(None),
    }
}
