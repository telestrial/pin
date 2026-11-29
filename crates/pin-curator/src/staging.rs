//! Picked bytes, held on the device that picked them until they reach Sia.
//!
//! A file the person chose exists only where they chose it until its upload lands, so this
//! half of a command can only ever be local (the doc says what is left to do; it cannot
//! carry the bytes). The client hands a file over in pieces — `begin`, `append` as many
//! times as it takes, `end` — and gets a staged id that a command then names. Nothing here
//! holds a whole file in memory except the memory fallback, which exists for where there
//! is nowhere else to put it.
//!
//! Where the bytes go: a directory on disk natively (under the Curator's own data dir), the
//! origin's private file system (OPFS) in a tab, through the `opfs` crate, which is one API
//! over both. In a tab, persistent storage can be missing or lie — Firefox's private mode
//! refuses every write, WebKit reports a write done and leaves an empty file (both seen in
//! `pin-spikes/opfs-probe`, 2026-11-19) — so a tab's store checks a small write reads back
//! before trusting the disk, and otherwise keeps staged files in memory and SAYS so through
//! `durable`. A staged file in memory does not survive the tab closing.
//!
//! On disk a staged file is two entries: `<id>`, the bytes, and `<id>.done`, written by
//! `end` with the size it checked. A file with no marker was never finished — the process
//! stopped part way, or the client gave up — and `sweep` removes it.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lock::Mutex;
use opfs::persistent::{DirectoryHandle, FileHandle, WritableFileStream};
use opfs::{
    CreateWritableOptions, DirectoryHandle as _, FileHandle as _, GetFileHandleOptions,
    WritableFileStream as _,
};
use tokio::io::{AsyncRead, ReadBuf};

/// How much of a staged file a reader asks the store for at once. Large enough that the
/// per-read cost vanishes against the bytes, small enough that a read never holds much in
/// memory; reading OPFS in 4 MiB ranges ran at 170–530 MB/s in the probe, far above any
/// upload rate.
const READ_CHUNK: usize = 4 * 1024 * 1024;

/// The suffix of the marker `end` writes beside a finished file.
const DONE: &str = ".done";

/// Where staged files live, and the files being written now.
pub struct Staging {
    place: Place,
    open: Mutex<HashMap<String, Open>>,
    /// Every file this process began. None of them is anybody else's to clear: a file
    /// staged a moment ago is waiting for the command that will name it.
    begun_here: Mutex<std::collections::HashSet<String>>,
    device: String,
    /// Notes, where the store is in memory (`read_note`).
    notes: Mutex<HashMap<String, Vec<u8>>>,
}

/// The file a disk store keeps its device id in.
const DEVICE: &str = "device";

enum Place {
    Disk(DirectoryHandle),
    /// Finished files, whole. Only where there is no disk to trust.
    Memory(Mutex<HashMap<String, Arc<Vec<u8>>>>),
}

/// A staged file still being written.
enum Open {
    Disk {
        writer: WritableFileStream,
        written: u64,
    },
    Memory(Vec<u8>),
}

/// What `begin` answers: the id a command will name, and whether the bytes outlive this
/// process.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Begun {
    #[serde(rename = "stagedID")]
    pub staged_id: String,
    pub durable: bool,
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

/// A staged id: 16 random bytes in hex. The client never makes one up, so a command can
/// only name what this store handed out.
fn mint() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    pin_crypto::fill_random(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether a name is one `mint` could have produced — checked before it touches a path.
fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn checked(id: &str) -> Result<(), String> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(format!("no staged file {id:?}"))
    }
}

impl Staging {
    /// A store in a directory on disk, keeping the device id it finds there, or minting one.
    pub async fn disk(dir: DirectoryHandle) -> Result<Self, String> {
        let device = match dir
            .get_file_handle_with_options(DEVICE, &GetFileHandleOptions { create: false })
            .await
        {
            Ok(file) => String::from_utf8(file.read().await.map_err(err)?)
                .ok()
                .filter(|d| valid_id(d))
                .ok_or("an unreadable device id")?,
            Err(_) => {
                let minted = mint()?;
                write_whole(&dir, DEVICE, minted.as_bytes()).await?;
                minted
            }
        };
        Ok(Staging {
            place: Place::Disk(dir),
            open: Mutex::new(HashMap::new()),
            begun_here: Mutex::new(std::collections::HashSet::new()),
            device,
            notes: Mutex::new(HashMap::new()),
        })
    }

    /// A store that keeps every staged file in memory, under a device id of its own: what
    /// it holds dies with it, so nothing staged here may be looked for after.
    pub fn memory() -> Self {
        Staging {
            place: Place::Memory(Mutex::new(HashMap::new())),
            open: Mutex::new(HashMap::new()),
            begun_here: Mutex::new(std::collections::HashSet::new()),
            device: mint().unwrap_or_else(|_| "0".repeat(32)),
            notes: Mutex::new(HashMap::new()),
        }
    }

    /// A small file kept here whole, beside the staged ones: state that has to outlive the
    /// doc on this device (`crate::withdrawn`). `None` when there is none. A note's name is
    /// never one a staged file could have, so nothing that clears staged files touches it.
    pub async fn read_note(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        note_name(name)?;
        match &self.place {
            Place::Disk(dir) => match dir
                .get_file_handle_with_options(name, &GetFileHandleOptions { create: false })
                .await
            {
                Ok(file) => Ok(Some(file.read().await.map_err(err)?)),
                Err(_) => Ok(None),
            },
            Place::Memory(_) => Ok(self.notes.lock().await.get(name).cloned()),
        }
    }

    /// Write a note whole, replacing what it held.
    pub async fn write_note(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        note_name(name)?;
        match &self.place {
            Place::Disk(dir) => write_whole(dir, name, bytes).await,
            Place::Memory(_) => {
                self.notes
                    .lock()
                    .await
                    .insert(name.to_string(), bytes.to_vec());
                Ok(())
            }
        }
    }

    /// Which store this is. A pending command names it as the place its files are, so
    /// another device of this identity knows it cannot do that part. Kept on disk, so a
    /// desktop or a tab is the same device across restarts.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The native store, at `path` (created if missing).
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn native(path: std::path::PathBuf) -> Result<Self, String> {
        tokio::fs::create_dir_all(&path).await.map_err(err)?;
        let staging = Self::disk(DirectoryHandle::from(path)).await?;
        staging.sweep().await?;
        Ok(staging)
    }

    /// A tab's store: the origin's private file system when a small write reads back
    /// whole, memory otherwise. The reason is logged, since `durable` is all a client sees.
    #[cfg(target_arch = "wasm32")]
    pub async fn web() -> Self {
        match Self::web_disk().await {
            Ok(staging) => staging,
            Err(why) => {
                log::warn!("curator staging: in memory, persistent storage unusable: {why}");
                Self::memory()
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    async fn web_disk() -> Result<Self, String> {
        let root = opfs::persistent::app_specific_dir().await.map_err(err)?;
        let dir = root
            .get_directory_handle_with_options(
                "pin-staging",
                &opfs::GetDirectoryHandleOptions { create: true },
            )
            .await
            .map_err(err)?;
        let staging = Self::disk(dir).await?;
        staging.check_disk().await?;
        staging.sweep().await?;
        Ok(staging)
    }

    /// Write a few bytes and read them back: a store that cannot do this cannot be trusted
    /// with a file the person picked.
    #[cfg(target_arch = "wasm32")]
    async fn check_disk(&self) -> Result<(), String> {
        let Place::Disk(dir) = &self.place else {
            return Ok(());
        };
        let mut dir = dir.clone();
        const PROBE: &[u8] = b"pin staging";
        let mut file = dir
            .get_file_handle_with_options("check", &GetFileHandleOptions { create: true })
            .await
            .map_err(err)?;
        let mut writer = file
            .create_writable_with_options(&CreateWritableOptions {
                keep_existing_data: false,
            })
            .await
            .map_err(err)?;
        writer.write_at_cursor_pos(PROBE).await.map_err(err)?;
        writer.close().await.map_err(err)?;
        let back = file.read().await.map_err(err)?;
        let _ = dir.remove_entry("check").await;
        if back == PROBE {
            Ok(())
        } else {
            Err(format!(
                "a {}-byte write read back as {} bytes",
                PROBE.len(),
                back.len()
            ))
        }
    }

    /// Whether staged bytes outlive this process.
    pub fn durable(&self) -> bool {
        matches!(self.place, Place::Disk(_))
    }

    /// Start a staged file.
    pub async fn begin(&self) -> Result<Begun, String> {
        let id = mint()?;
        let open = match &self.place {
            Place::Disk(dir) => {
                let mut file = dir
                    .get_file_handle_with_options(&id, &GetFileHandleOptions { create: true })
                    .await
                    .map_err(err)?;
                let writer = file
                    .create_writable_with_options(&CreateWritableOptions {
                        keep_existing_data: false,
                    })
                    .await
                    .map_err(err)?;
                Open::Disk { writer, written: 0 }
            }
            Place::Memory(_) => Open::Memory(Vec::new()),
        };
        self.open.lock().await.insert(id.clone(), open);
        self.begun_here.lock().await.insert(id.clone());
        Ok(Begun {
            staged_id: id,
            durable: self.durable(),
        })
    }

    /// Add the next piece of a staged file. Answers how much has been written in all.
    pub async fn append(&self, id: &str, bytes: &[u8]) -> Result<u64, String> {
        checked(id)?;
        let mut open = self.open.lock().await;
        match open.get_mut(id) {
            Some(Open::Disk { writer, written }) => {
                writer.write_at_cursor_pos(bytes).await.map_err(err)?;
                *written += bytes.len() as u64;
                Ok(*written)
            }
            Some(Open::Memory(held)) => {
                held.extend_from_slice(bytes);
                Ok(held.len() as u64)
            }
            None => Err(format!("staged file {id} is not open")),
        }
    }

    /// Finish a staged file, checking the store holds every byte it was given. Answers
    /// the size. A file that does not check is removed: it is not the file that was
    /// picked, and nothing may upload it.
    pub async fn end(&self, id: &str) -> Result<u64, String> {
        checked(id)?;
        let Some(open) = self.open.lock().await.remove(id) else {
            return Err(format!("staged file {id} is not open"));
        };
        match (&self.place, open) {
            (
                Place::Disk(dir),
                Open::Disk {
                    mut writer,
                    written,
                },
            ) => {
                writer.close().await.map_err(err)?;
                let file = dir
                    .get_file_handle_with_options(id, &GetFileHandleOptions { create: false })
                    .await
                    .map_err(err)?;
                let size = file.size().await.map_err(err)? as u64;
                if size != written {
                    let _ = self.remove(id).await;
                    return Err(format!(
                        "staged file {id} holds {size} bytes of the {written} written"
                    ));
                }
                write_whole(dir, &format!("{id}{DONE}"), size.to_string().as_bytes()).await?;
                Ok(size)
            }
            (Place::Memory(done), Open::Memory(bytes)) => {
                let size = bytes.len() as u64;
                done.lock().await.insert(id.to_string(), Arc::new(bytes));
                Ok(size)
            }
            _ => Err("staged file opened in another store".to_string()),
        }
    }

    /// The size of a finished staged file, or `None` when there is no such file here.
    pub async fn size(&self, id: &str) -> Result<Option<u64>, String> {
        if !valid_id(id) {
            return Ok(None);
        }
        match &self.place {
            Place::Disk(dir) => {
                let marker = match dir
                    .get_file_handle_with_options(
                        &format!("{id}{DONE}"),
                        &GetFileHandleOptions { create: false },
                    )
                    .await
                {
                    Ok(marker) => marker,
                    Err(_) => return Ok(None),
                };
                let text = marker.read().await.map_err(err)?;
                let size = std::str::from_utf8(&text)
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("staged file {id}: unreadable marker"))?;
                Ok(Some(size))
            }
            Place::Memory(done) => Ok(done.lock().await.get(id).map(|b| b.len() as u64)),
        }
    }

    /// Read a finished staged file from the start, a piece at a time.
    pub async fn reader(&self, id: &str) -> Result<StagedReader, String> {
        let size = self
            .size(id)
            .await?
            .ok_or_else(|| format!("no staged file {id}"))?;
        match &self.place {
            Place::Disk(dir) => {
                let file = dir
                    .get_file_handle_with_options(id, &GetFileHandleOptions { create: false })
                    .await
                    .map_err(err)?;
                Ok(StagedReader::Disk {
                    file,
                    size: size as usize,
                    pos: 0,
                    buf: Vec::new(),
                    at: 0,
                    reading: None,
                })
            }
            Place::Memory(done) => {
                let bytes = done
                    .lock()
                    .await
                    .get(id)
                    .cloned()
                    .ok_or_else(|| format!("no staged file {id}"))?;
                Ok(StagedReader::Memory { bytes, at: 0 })
            }
        }
    }

    /// Remove a staged file, finished or not. Removing one that is not there is done.
    pub async fn remove(&self, id: &str) -> Result<(), String> {
        checked(id)?;
        self.open.lock().await.remove(id);
        match &self.place {
            Place::Disk(dir) => {
                let mut dir = dir.clone();
                for name in [format!("{id}{DONE}"), id.to_string()] {
                    if dir
                        .get_file_handle_with_options(
                            &name,
                            &GetFileHandleOptions { create: false },
                        )
                        .await
                        .is_ok()
                    {
                        dir.remove_entry(&name).await.map_err(err)?;
                    }
                }
                Ok(())
            }
            Place::Memory(done) => {
                done.lock().await.remove(id);
                Ok(())
            }
        }
    }

    /// Every finished staged file, by id.
    pub async fn finished(&self) -> Result<Vec<String>, String> {
        match &self.place {
            Place::Disk(dir) => {
                let mut ids: Vec<String> = names(dir)
                    .await?
                    .into_iter()
                    .filter_map(|n| n.strip_suffix(DONE).map(str::to_string))
                    .filter(|id| valid_id(id))
                    .collect();
                ids.sort();
                Ok(ids)
            }
            Place::Memory(done) => {
                let mut ids: Vec<String> = done.lock().await.keys().cloned().collect();
                ids.sort();
                Ok(ids)
            }
        }
    }

    /// The finished files nothing needs: not in `named` (what pending commands still have to
    /// upload) and not begun by this process. A file staged by an earlier run that no command
    /// names was abandoned — the app closed before the command was sent, or the command was
    /// finished or cancelled by another device — and only this device can clear it.
    pub async fn unused(
        &self,
        named: &std::collections::HashSet<String>,
    ) -> Result<Vec<String>, String> {
        let begun = self.begun_here.lock().await.clone();
        Ok(self
            .finished()
            .await?
            .into_iter()
            .filter(|id| !named.contains(id) && !begun.contains(id))
            .collect())
    }

    /// Remove every file that was never finished. Run where nothing can be writing — when
    /// the store opens — since a file being written has no marker yet either.
    pub async fn sweep(&self) -> Result<usize, String> {
        let Place::Disk(dir) = &self.place else {
            return Ok(0);
        };
        let names = names(dir).await?;
        let mut removed = 0;
        for name in &names {
            let unfinished = valid_id(name) && !names.contains(&format!("{name}{DONE}"));
            if unfinished && !self.open.lock().await.contains_key(name) {
                self.remove(name).await?;
                removed += 1;
            }
        }
        if removed > 0 {
            log::info!("curator staging: removed {removed} unfinished file(s)");
        }
        Ok(removed)
    }
}

/// A note's name: a plain word, never a staged id or its marker, nor the device file.
fn note_name(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain && !valid_id(name) && name != DEVICE {
        Ok(())
    } else {
        Err(format!("not a note name: {name:?}"))
    }
}

async fn names(dir: &DirectoryHandle) -> Result<Vec<String>, String> {
    use n0_future::StreamExt;
    let entries = dir.entries().await.map_err(err)?;
    let mut entries = std::pin::pin!(entries);
    let mut out = Vec::new();
    while let Some(entry) = entries.next().await {
        let (name, _) = entry.map_err(err)?;
        out.push(name);
    }
    Ok(out)
}

async fn write_whole(dir: &DirectoryHandle, name: &str, bytes: &[u8]) -> Result<(), String> {
    let mut file = dir
        .get_file_handle_with_options(name, &GetFileHandleOptions { create: true })
        .await
        .map_err(err)?;
    let mut writer = file
        .create_writable_with_options(&CreateWritableOptions {
            keep_existing_data: false,
        })
        .await
        .map_err(err)?;
    writer.write_at_cursor_pos(bytes).await.map_err(err)?;
    writer.close().await.map_err(err)
}

#[cfg(not(target_arch = "wasm32"))]
type Reading = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;
#[cfg(target_arch = "wasm32")]
type Reading = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>>;

/// A finished staged file as an `AsyncRead`, which is what an upload takes.
pub enum StagedReader {
    Disk {
        file: FileHandle,
        size: usize,
        /// Where the next range starts.
        pos: usize,
        /// The range read last, and how much of it has been handed out.
        buf: Vec<u8>,
        at: usize,
        reading: Option<Reading>,
    },
    Memory {
        bytes: Arc<Vec<u8>>,
        at: usize,
    },
}

impl StagedReader {
    /// Bytes already in memory, read the same way: what an upload takes beside staged files.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        StagedReader::Memory {
            bytes: Arc::new(bytes),
            at: 0,
        }
    }
}

impl AsyncRead for StagedReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            StagedReader::Memory { bytes, at } => {
                let n = out.remaining().min(bytes.len() - *at);
                out.put_slice(&bytes[*at..*at + n]);
                *at += n;
                Poll::Ready(Ok(()))
            }
            StagedReader::Disk {
                file,
                size,
                pos,
                buf,
                at,
                reading,
            } => loop {
                if *at < buf.len() {
                    let n = out.remaining().min(buf.len() - *at);
                    out.put_slice(&buf[*at..*at + n]);
                    *at += n;
                    return Poll::Ready(Ok(()));
                }
                if *pos >= *size {
                    return Poll::Ready(Ok(()));
                }
                let pending = reading.get_or_insert_with(|| {
                    let file = file.clone();
                    let range = *pos..(*pos + READ_CHUNK).min(*size);
                    Box::pin(async move { file.read_range(range).await.map_err(err) })
                });
                match pending.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(result) => {
                        *reading = None;
                        let got = result.map_err(std::io::Error::other)?;
                        if got.is_empty() {
                            return Poll::Ready(Err(std::io::Error::other(format!(
                                "staged file ended at {pos} of {size} bytes"
                            ))));
                        }
                        *pos += got.len();
                        *buf = got;
                        *at = 0;
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    fn temp_dir() -> std::path::PathBuf {
        let mut name = [0u8; 8];
        pin_crypto::fill_random(&mut name).unwrap();
        let hex: String = name.iter().map(|b| format!("{b:02x}")).collect();
        std::env::temp_dir().join(format!("pin-staging-test-{hex}"))
    }

    /// Bytes that differ at every offset, so a misplaced range cannot read as right.
    fn bytes(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| (i.wrapping_mul(31) ^ (i >> 11)) as u8)
            .collect()
    }

    async fn stage(staging: &Staging, data: &[u8], piece: usize) -> String {
        let begun = staging.begin().await.unwrap();
        for chunk in data.chunks(piece) {
            staging.append(&begun.staged_id, chunk).await.unwrap();
        }
        assert_eq!(
            staging.end(&begun.staged_id).await.unwrap(),
            data.len() as u64
        );
        begun.staged_id
    }

    async fn read_all(staging: &Staging, id: &str) -> Vec<u8> {
        let mut out = Vec::new();
        staging
            .reader(id)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        out
    }

    async fn both() -> Vec<(Staging, Option<std::path::PathBuf>)> {
        let dir = temp_dir();
        vec![
            (Staging::native(dir.clone()).await.unwrap(), Some(dir)),
            (Staging::memory(), None),
        ]
    }

    #[tokio::test]
    async fn a_file_staged_in_pieces_reads_back_whole_across_read_ranges() {
        // Past two of the reader's ranges, ending part way into a third.
        let data = bytes(2 * READ_CHUNK + 12_345);
        for (staging, dir) in both().await {
            let id = stage(&staging, &data, 1_000_003).await;
            assert_eq!(staging.size(&id).await.unwrap(), Some(data.len() as u64));
            assert!(
                read_all(&staging, &id).await == data,
                "durable {}",
                staging.durable()
            );
            assert_eq!(staging.finished().await.unwrap(), vec![id]);
            if let Some(dir) = dir {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[tokio::test]
    async fn an_empty_file_stages_and_reads_back_empty() {
        for (staging, dir) in both().await {
            let id = stage(&staging, &[], 1).await;
            assert_eq!(read_all(&staging, &id).await, Vec::<u8>::new());
            if let Some(dir) = dir {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[tokio::test]
    async fn an_unfinished_file_is_not_offered_and_is_swept_when_the_store_opens() {
        let dir = temp_dir();
        let staging = Staging::native(dir.clone()).await.unwrap();
        let done = stage(&staging, b"kept", 2).await;
        let begun = staging.begin().await.unwrap();
        staging.append(&begun.staged_id, b"half").await.unwrap();
        assert_eq!(staging.size(&begun.staged_id).await.unwrap(), None);
        assert!(staging.reader(&begun.staged_id).await.is_err());
        let device = staging.device().to_string();
        drop(staging);

        // The process stopped part way: a new store finds the half-written file.
        let reopened = Staging::native(dir.clone()).await.unwrap();
        assert_eq!(
            reopened.device(),
            device,
            "the same device across a restart"
        );
        assert!(!dir.join(&begun.staged_id).exists());
        assert_eq!(reopened.finished().await.unwrap(), vec![done.clone()]);
        assert_eq!(read_all(&reopened, &done).await, b"kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_removed_file_is_gone_and_removing_it_again_is_done() {
        for (staging, dir) in both().await {
            let id = stage(&staging, b"gone soon", 3).await;
            staging.remove(&id).await.unwrap();
            assert_eq!(staging.size(&id).await.unwrap(), None);
            assert!(staging.finished().await.unwrap().is_empty());
            staging.remove(&id).await.unwrap();
            if let Some(dir) = dir {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[tokio::test]
    async fn a_file_is_unused_only_when_nothing_names_it_and_an_earlier_run_staged_it() {
        let dir = temp_dir();
        let earlier = Staging::native(dir.clone()).await.unwrap();
        let named = stage(&earlier, b"named", 2).await;
        let abandoned = stage(&earlier, b"abandoned", 2).await;
        let keep: std::collections::HashSet<String> = [named.clone()].into();
        assert!(
            earlier.unused(&keep).await.unwrap().is_empty(),
            "what this process staged is never unused"
        );
        drop(earlier);

        let now = Staging::native(dir.clone()).await.unwrap();
        let fresh = stage(&now, b"just now", 2).await;
        assert_eq!(now.unused(&keep).await.unwrap(), vec![abandoned]);
        assert!(!now.unused(&keep).await.unwrap().contains(&fresh));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_name_the_store_did_not_mint_touches_nothing() {
        let staging = Staging::memory();
        for id in ["../escape", "ABCDEF0123456789ABCDEF0123456789", "short", ""] {
            assert!(staging.append(id, b"x").await.is_err(), "{id}");
            assert!(staging.end(id).await.is_err(), "{id}");
            assert!(staging.remove(id).await.is_err(), "{id}");
            assert_eq!(staging.size(id).await.unwrap(), None, "{id}");
        }
    }
}
