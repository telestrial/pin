//! The channel locator's round-trip, run natively.
//!
//! Same crate the browser reaches through wasm (`pin_channel`), reached here over IPC
//! for the same reason Sia itself is: the connected session lives in THIS process, not
//! in the WebView. The wasm session is never connected on desktop — `connectSiaClient`
//! hands the AppKey to this backend instead — so a channel read attempted in the WebView
//! fails instantly with "Sia is not connected".
//!
//! Running it here also means the round-trip gets the good transports on both halves:
//! native QUIC for the Sia object (no WebView2 byte-stream wart) and the Mainline DHT
//! directly for the pointer, rather than public relays whose read-after-write lag is
//! measured in minutes.

use crate::sia::SiaState;

fn key32(channel_key: &[u8]) -> Result<[u8; 32], String> {
    channel_key
        .try_into()
        .map_err(|_| format!("channel key must be 32 bytes; got {}", channel_key.len()))
}

/// Commit an owned channel's manifest through the Curator: seal it as its author, upload
/// it, point the locator at it, record the publish state and the blob, reclaim the
/// generation two back, and ask delivery.
#[tauri::command]
pub async fn channel_commit(
    state: tauri::State<'_, SiaState>,
    curator: tauri::State<'_, crate::curator::CuratorState>,
    app_key_hex: String,
    channel_key: Vec<u8>,
    manifest_json: String,
) -> Result<pin_channel::Published, String> {
    let app_key = pin_derive::decode_app_key(&app_key_hex).ok_or("app key must be 64 hex chars")?;
    let key = key32(&channel_key)?;
    let engine = crate::curator::current_engine(&curator)?;
    state
        .run(move |s| async move {
            let ctx = pin_curator::OwnManifestContext {
                doc: engine.doc.clone(),
                blobs: (*engine.blobs).clone(),
                author_id: engine.author_id,
                app_key,
                sia: s,
                asks: engine.asks.clone(),
            };
            pin_curator::commit_own_manifest(&ctx, &key, &manifest_json)
                .await
                .inspect_err(|e| log::warn!("curator manifest: commit: {e}"))
        })
        .await
}

/// Read a channel from K alone. `None` when the locator resolves to nothing.
///
/// `app_key_hex` opens a manifest with no read key in its head: as its author when this
/// identity wrote it, or with a key the Curator climbed to as a member.
#[tauri::command]
pub async fn channel_resolve(
    state: tauri::State<'_, SiaState>,
    curator: tauri::State<'_, crate::curator::CuratorState>,
    channel_key: Vec<u8>,
    author: String,
    app_key_hex: Option<String>,
) -> Result<Option<pin_channel::Resolved>, String> {
    let key = key32(&channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(pin_derive::decode_app_key);
    let engine = crate::curator::current_engine(&curator).ok();
    let readers = crate::curator::current_readers(&curator);
    state
        .run(move |s| async move {
            let blobs = engine.as_ref().map(|e| (*e.blobs).clone());
            let holdings = holdings(engine.as_deref(), blobs.as_ref(), app_key.as_ref());
            pin_curator::resolve_channel(&s, &holdings, readers.as_ref(), &key, &author).await
        })
        .await
}

/// Open a sealed manifest blob — the path a cached copy takes — with what the Curator
/// holds for one whose head carries no read key.
///
/// Here rather than in the WebView, unlike before: a member's climbed keys live in the
/// Curator's doc, which the WebView's wasm never opens on desktop.
#[tauri::command]
pub async fn channel_open_blob(
    curator: tauri::State<'_, crate::curator::CuratorState>,
    channel_key: Vec<u8>,
    author: String,
    blob: String,
    app_key_hex: Option<String>,
) -> Result<String, String> {
    let key = key32(&channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(pin_derive::decode_app_key);
    let engine = crate::curator::current_engine(&curator).ok();
    let blobs = engine.as_ref().map(|e| (*e.blobs).clone());
    let holdings = holdings(engine.as_deref(), blobs.as_ref(), app_key.as_ref());
    pin_curator::open_channel_object(&holdings, &key, &blob, pin_channel::Kind::Manifest, &author)
        .await
        .map(|(json, _)| json)
}

/// What this process holds for opening channel objects: the Curator's doc when it is
/// running, and the AppKey a caller passed.
fn holdings<'a>(
    engine: Option<&'a crate::docstore::DocEngine>,
    blobs: Option<&'a iroh_blobs::api::Store>,
    app_key: Option<&'a [u8; 32]>,
) -> pin_curator::Holdings<'a> {
    pin_curator::Holdings {
        doc: engine.zip(blobs).map(|(e, b)| (&e.doc, b, e.author_id)),
        app_key,
    }
}

/// Who follows a private channel, read from its published tallies and checked, as JSON —
/// or `None` when no tallies are published. Opened with what the Curator holds, since a
/// member's climbed keys live in its doc.
#[tauri::command]
pub async fn channel_audit_followers(
    state: tauri::State<'_, SiaState>,
    curator: tauri::State<'_, crate::curator::CuratorState>,
    channel_key: Vec<u8>,
    author: String,
    app_key_hex: Option<String>,
    viewer: Option<String>,
) -> Result<Option<String>, String> {
    let key = key32(&channel_key)?;
    let app_key = app_key_hex.as_deref().and_then(pin_derive::decode_app_key);
    let engine = crate::curator::current_engine(&curator).ok();
    let readers = crate::curator::current_readers(&curator);
    state
        .run(move |s| async move {
            let blobs = engine.as_ref().map(|e| (*e.blobs).clone());
            let holdings = holdings(engine.as_deref(), blobs.as_ref(), app_key.as_ref());
            let audit = pin_curator::followers::audit_followers(
                &s,
                &holdings,
                readers.as_ref(),
                &key,
                &author,
                viewer.as_deref(),
            )
            .await?;
            audit
                .map(|a| serde_json::to_string(&a).map_err(|e| format!("encode: {e}")))
                .transpose()
        })
        .await
}
