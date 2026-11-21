//! The desktop's staged files: picked bytes the frontend hands the Curator in pieces, kept
//! under the app's local data dir until their upload lands. The store and its rules are
//! `pin_curator::staging`; these are the IPC wrappers. Pieces arrive as raw request
//! bodies — a JSON byte array is a list of numbers, measured at ~5 MB/s against ~60 MB/s
//! raw (pin-spikes/ipc-probe, 2026-11-20).

use std::sync::Arc;

use pin_curator::staging::Staging;
use tauri::Manager;
use tokio::sync::OnceCell;

/// The header a piece names its staged file in, since the body is the bytes.
const STAGED_ID_HEADER: &str = "pin-staged-id";

#[derive(Default)]
pub struct StagingState(OnceCell<Arc<Staging>>);

impl StagingState {
    /// The store, opened on first use. Beside the Curator's own dir rather than in it:
    /// an account reset clears that dir, and a file staged under it would vanish from
    /// beneath a store still holding it open.
    pub async fn get(&self, app: &tauri::AppHandle) -> Result<Arc<Staging>, String> {
        self.0
            .get_or_try_init(|| async {
                let dir = app
                    .path()
                    .app_local_data_dir()
                    .map_err(|e| format!("no local data dir: {e}"))?
                    .join("staging");
                Ok(Arc::new(Staging::native(dir).await?))
            })
            .await
            .cloned()
    }
}

/// Start a staged file. Answers `{stagedID, durable}`.
#[tauri::command]
pub async fn curator_stage_begin(
    app: tauri::AppHandle,
    state: tauri::State<'_, StagingState>,
) -> Result<String, String> {
    let begun = state.get(&app).await?.begin().await?;
    serde_json::to_string(&begun).map_err(|e| e.to_string())
}

/// Add the next piece of a staged file: the raw body, its file named in a header. Answers
/// how much has been written in all.
#[tauri::command]
pub async fn curator_stage_append(
    app: tauri::AppHandle,
    state: tauri::State<'_, StagingState>,
    request: tauri::ipc::Request<'_>,
) -> Result<u64, String> {
    let id = request
        .headers()
        .get(STAGED_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| format!("a piece needs its staged file in `{STAGED_ID_HEADER}`"))?
        .to_string();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("a piece is a raw byte body".to_string());
    };
    state.get(&app).await?.append(&id, bytes).await
}

/// Finish a staged file. Answers its size.
#[tauri::command]
pub async fn curator_stage_end(
    app: tauri::AppHandle,
    state: tauri::State<'_, StagingState>,
    staged_id: String,
) -> Result<u64, String> {
    state.get(&app).await?.end(&staged_id).await
}

/// Let go of a staged file nothing will upload: a draft given up before its upload began.
#[tauri::command]
pub async fn curator_stage_discard(
    app: tauri::AppHandle,
    state: tauri::State<'_, StagingState>,
    staged_id: String,
) -> Result<(), String> {
    state.get(&app).await?.remove(&staged_id).await
}

/// A post's files uploaded before the post is made, kept under the client's upload id until
/// `publish-post` names them or the client abandons them (`pin_curator::uploads`).
#[derive(Default)]
pub struct UploadsState(pub Arc<pin_curator::uploads::Uploads>);

/// Upload staged files under the request's upload id: `{uploadID, files: [{stagedID,
/// mimeType, filename?}]}`. Sends `[sent, expected]` on `on_progress` per shard sent;
/// `expected` is an estimate, and `sent` can pass it. Answers the attachments, in order, as
/// JSON.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn curator_upload(
    app: tauri::AppHandle,
    curator: tauri::State<'_, crate::curator::CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    staging: tauri::State<'_, StagingState>,
    uploads: tauri::State<'_, UploadsState>,
    request: String,
    on_progress: tauri::ipc::Channel<(u64, u64)>,
) -> Result<String, String> {
    let request: pin_curator::uploads::UploadRequest =
        serde_json::from_str(&request).map_err(|e| e.to_string())?;
    let ctx = crate::curator::engine_ctx(&curator)?;
    let staging = staging.get(&app).await?;
    let uploads = uploads.0.clone();
    sia.run(move |session| async move {
        let mut total = 0;
        for file in &request.files {
            total += staging.size(&file.staged_id).await?.unwrap_or(0);
        }
        let expected = pin_sia::packed_upload_shards(total);
        let sent = std::sync::atomic::AtomicU64::new(0);
        let on_shard: pin_sia::ShardCallback = Arc::new(move || {
            let n = sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let _ = on_progress.send((n, expected));
        });
        let made = uploads
            .upload(
                &pin_curator::SiaPublisher::new(&ctx, session),
                &staging,
                request,
                Some(on_shard),
            )
            .await?;
        serde_json::to_string(&made).map_err(|e| e.to_string())
    })
    .await
}

/// Give up on an upload: what it made is deleted, now or when it lands.
#[tauri::command]
pub async fn curator_abandon_upload(
    curator: tauri::State<'_, crate::curator::CuratorState>,
    sia: tauri::State<'_, crate::sia::SiaState>,
    uploads: tauri::State<'_, UploadsState>,
    upload_id: String,
) -> Result<(), String> {
    let ctx = crate::curator::engine_ctx(&curator)?;
    let uploads = uploads.0.clone();
    sia.run(move |session| async move {
        uploads
            .abandon(&pin_curator::SiaPublisher::new(&ctx, session), &upload_id)
            .await;
        Ok(())
    })
    .await
}
