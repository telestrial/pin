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
