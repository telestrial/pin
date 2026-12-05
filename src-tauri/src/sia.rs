// The desktop's Sia commands — thin Tauri wrappers over `pin_sia`, the same crate
// the browser reaches through wasm. What differs between the two is the hop, not the
// behaviour: the walk, the descriptors and the connect flow have one definition.
//
// WHY THE DESKTOP HAS ITS OWN HOP AT ALL: the browser SDK's download path fails in
// WebView2 ("readable byte streams not supported"). Running Sia in this process
// instead — native QUIC, no browser byte-stream dependency — is the fix, and it also
// means Sia keeps working when the window is closed to the tray.
//
// EXECUTION MODEL: a dedicated multi-thread tokio runtime with the full driver set
// (`enable_all`), so the net/IO driver Sia's QUIC needs is guaranteed regardless of
// what Tauri's own runtime enables. Async commands run off the main thread on Tauri's
// runtime and dispatch the Sia futures onto ours via `rt.spawn(..).await` — the future
// is polled by a runtime known to have the driver, and awaiting the JoinHandle is a
// plain future poll.
//
// BYTES OVER IPC: raw, no base64. Downloads return raw bytes via `tauri::ipc::Response`
// (an ArrayBuffer in JS). Uploads are the Curator's, which stages picked files through its
// own commands.

use std::sync::Arc;

use pin_sia::Session;

/// Tauri-managed state: the dedicated Sia runtime plus the session it drives.
pub struct SiaState {
    rt: tokio::runtime::Runtime,
    session: Arc<Session>,
}

impl Default for SiaState {
    fn default() -> Self {
        SiaState {
            rt: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("sia tokio runtime"),
            session: Arc::new(Session::new()),
        }
    }
}

impl SiaState {
    /// Run a Sia call on the dedicated runtime.
    ///
    /// Takes a closure rather than a future so the session `Arc` is cloned on this
    /// side and moved in, keeping every command below to a single line of plumbing.
    pub(crate) async fn run<T, F, Fut>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(Arc<Session>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<T, String>> + Send,
        T: Send + 'static,
    {
        let session = self.session.clone();
        self.rt
            .spawn(async move { f(session).await })
            .await
            .map_err(|e| format!("task: {e}"))?
    }

    /// The connected session itself, for work that outlives a single call.
    ///
    /// `run` is the right shape for a request/response command, but the Curator's loops
    /// never return — awaiting one would hold the caller forever. They take the session
    /// and are placed on the runtime directly instead (see `detach`).
    pub(crate) fn session(&self) -> Arc<Session> {
        self.session.clone()
    }

    /// Place a long-lived task on the Sia runtime.
    ///
    /// The runtime matters: the SDK spawns its own background work (host refresh,
    /// connection pre-warming, per-shard transfers), and it lands on whichever runtime
    /// the future is polled from. This one is built `enable_all`, so the timers and IO
    /// drivers that work needs are present.
    ///
    /// Returns the handle to abort it. The Curator's loops run forever by design, so
    /// without one there is no way to stop them — they outlived the Curator that
    /// started them, kept its doc handles alive, and so kept the store's files open
    /// after it had supposedly shut down.
    pub(crate) fn detach<F>(&self, fut: F) -> tokio::task::AbortHandle
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.rt.spawn(fut).abort_handle()
    }
}

// --- commands ------------------------------------------------------------------

/// Connect from the AppKey the frontend already unlocked. Overwrites any previous
/// connection, so re-onboarding lands cleanly.
#[tauri::command]
pub async fn sia_connect(
    state: tauri::State<'_, SiaState>,
    app_key_hex: String,
    indexer_url: String,
) -> Result<(), String> {
    let recognized = state
        .run(move |s| async move { s.connect(&app_key_hex, &indexer_url).await })
        .await?;
    if !recognized {
        return Err("indexer did not recognize this app key".to_string());
    }
    Ok(())
}

/// Returns raw bytes as an ArrayBuffer — the subscriber read path WebView2's browser
/// SDK rejects, done natively.
#[tauri::command]
pub async fn sia_download_item(
    state: tauri::State<'_, SiaState>,
    url: String,
) -> Result<tauri::ipc::Response, String> {
    let bytes = state
        .run(move |s| async move { s.download_item(&url).await })
        .await?;
    Ok(tauri::ipc::Response::new(bytes))
}
