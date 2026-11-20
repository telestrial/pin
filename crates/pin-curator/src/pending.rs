//! Commands accepted and not yet finished, and the loop that finishes them.
//!
//! A command that cannot be done in one doc write — one that uploads to Sia, or deletes from
//! it — is ACCEPTED by writing a record of it here, `pending/<command id>`, and answered at
//! once. The work is then done by `run_pending_loop`, step by step, until it is finished or
//! the record is withdrawn. The record is what says the work is outstanding, so whichever
//! instance of this identity is running finishes it: a phone that accepted a delete and then
//! died leaves it to the desktop. Memory only decides WHEN — the retry schedule is lost with
//! the process, and a restart simply tries everything again.
//!
//! Every step can run twice. A step that has to remember something across a crash writes it
//! into the record before the step that would make it unrecoverable: delete-post records the
//! objects it will free before the commit that takes the post out of the manifest, because
//! after it nothing can work them out again.
//!
//! Sia is behind `Publisher`, so a test drives every step over a fake and a crash between any
//! two of them is a test rather than a hope.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::{delete_record, list_rkeys, read_record, write_record};

/// A pending command as the doc holds it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// What is to be done.
    pub work: Work,
    /// When it was accepted.
    pub at: String,
    /// Why the last attempt failed, while it is failing. Written only when the reason
    /// changes, so a command failing the same way on every retry costs no doc write — and no
    /// snapshot upload — per retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// The work a pending command stands for. Tagged `verb`, as the command that made it is.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "verb", rename_all = "kebab-case")]
pub enum Work {
    /// Take one of this identity's posts down everywhere it is.
    DeletePost {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        /// What taking the post out frees, recorded BEFORE the commit that takes it out —
        /// once it is out, the manifest no longer says. Absent until then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Removed>,
    },
}

/// What a deleted post leaves to clean up once it is out of its manifest.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    /// Sia objects nothing else of this identity's referenced when they were recorded.
    /// Re-checked against the references as they stand when they are deleted.
    #[serde(rename = "objectIDs")]
    pub object_ids: Vec<String>,
    /// The content hash of each attachment, whose own subjects carry endorsements too.
    pub attachments: Vec<String>,
}

impl Work {
    /// The record a command writes when it is accepted.
    pub fn delete_post(channel_id: &str, published_at: &str) -> Self {
        Work::DeletePost {
            channel_id: channel_id.into(),
            published_at: published_at.into(),
            removed: None,
        }
    }
}

/// What the pending loop needs of Sia: committing an owned manifest, and deleting objects.
/// Generic rather than `dyn` for the reason `net::Network` is.
pub trait Publisher {
    /// Commit an owned channel's manifest: upload, point, and record it in the doc, as
    /// `own_manifest::commit_own_manifest` does.
    fn commit(
        &self,
        channel_key: &[u8; 32],
        manifest_json: &str,
    ) -> impl Future<Output = Result<(), String>>;
    /// Delete these objects. Answers the ones that could not be deleted; an object already
    /// gone counts as deleted.
    fn delete_objects(&self, ids: Vec<String>) -> impl Future<Output = Vec<String>>;
}

/// Sia itself.
pub struct SiaPublisher(pub crate::OwnManifestContext);

impl Publisher for SiaPublisher {
    async fn commit(&self, channel_key: &[u8; 32], manifest_json: &str) -> Result<(), String> {
        crate::own_manifest::commit_own_manifest(&self.0, channel_key, manifest_json)
            .await
            .map(|_| ())
    }

    async fn delete_objects(&self, ids: Vec<String>) -> Vec<String> {
        if ids.is_empty() {
            return Vec::new();
        }
        crate::reclaim(&self.0.sia, ids, "pending")
            .await
            .failed
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }
}

/// Everything the pending loop needs.
pub struct PendingContext<P: Publisher> {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    pub app_key: [u8; 32],
    pub asks: crate::Asks,
    pub publisher: P,
}

/// Every pending command, by command id. A record that will not parse — a verb a newer
/// client wrote, say — is left out rather than failing the rest; it stays in the doc for an
/// instance that understands it.
pub async fn list_pending(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
) -> Result<Vec<(String, Pending)>, String> {
    let mut out = Vec::new();
    for rkey in list_rkeys(doc, author_id, pin_derive::PENDING_COLLECTION).await? {
        let Some(id) = rkey.strip_suffix(';') else {
            continue;
        };
        if let Some(pending) = read_pending(doc, blobs, author_id, id).await {
            out.push((id.to_string(), pending));
        }
    }
    Ok(out)
}

async fn read_pending(doc: &Doc, blobs: &Store, author_id: AuthorId, id: &str) -> Option<Pending> {
    let raw = read_record(
        doc,
        blobs,
        author_id,
        pin_derive::PENDING_COLLECTION,
        &pin_derive::pending_rkey(id),
    )
    .await
    .ok()
    .flatten()?;
    match serde_json::from_slice(&raw) {
        Ok(p) => Some(p),
        Err(e) => {
            log::warn!("curator pending: {id} will not read here ({e}); left for another instance");
            None
        }
    }
}

async fn write_pending<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    pending: &Pending,
) -> Result<(), String> {
    let json = serde_json::to_vec(pending).map_err(|e| format!("encode pending: {e}"))?;
    write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::PENDING_COLLECTION,
        &pin_derive::pending_rkey(id),
        json,
    )
    .await
}

/// Do one pending command to the end. `Ok` means finished and its record gone.
pub async fn finish<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    pending: Pending,
    now: &str,
) -> Result<(), String> {
    match &pending.work {
        Work::DeletePost { .. } => delete_post(ctx, id, pending, now).await?,
    }
    delete_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::PENDING_COLLECTION,
        &pin_derive::pending_rkey(id),
    )
    .await
}

/// One owned channel's manifest, as its author opens it, or `None` when there is none to open.
async fn own_manifest<P: Publisher>(
    ctx: &PendingContext<P>,
    channel_id: &str,
    k: &[u8; 32],
) -> Option<pin_manifest::ChannelManifest> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        channel_id,
    )
    .await
    .ok()
    .flatten()?;
    let blob = String::from_utf8(raw).ok()?;
    let (json, _) =
        pin_channel::open_as_author(&ctx.app_key, k, &blob, pin_channel::Kind::Manifest).ok()?;
    serde_json::from_slice(&json).ok()
}

/// Every Sia object this identity's channels other than `except` and its pins reference —
/// the set a deletion must leave alone. The same two sources the frontend's protection read
/// (`objectIDsInManifests`, `objectIDsReferencedBy`).
///
/// An owned channel whose manifest will not open, or a pin that will not, makes this an
/// ERROR rather than a smaller set: a reference it could not read is a reference it would
/// delete under, which is deny-by-absence.
async fn referenced<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    except: Option<&str>,
) -> Result<HashSet<String>, String> {
    let mut set = HashSet::new();
    for owned in &settings.own_channels {
        if Some(owned.channel_id.as_str()) == except {
            continue;
        }
        let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
            .ok_or_else(|| format!("{}: not a channel key", owned.channel_id))?;
        let held = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &owned.channel_id,
        )
        .await?;
        // A channel with no manifest recorded has published nothing it could reference.
        if held.is_none() {
            continue;
        }
        let manifest = own_manifest(ctx, &owned.channel_id, &k)
            .await
            .ok_or_else(|| format!("{}: manifest will not open", owned.channel_id))?;
        set.extend(pin_manifest::surviving_object_ids(
            &manifest,
            &HashSet::new(),
        ));
    }
    let key = pin_derive::pinned_key(&ctx.app_key);
    for rkey in list_rkeys(&ctx.doc, ctx.author_id, pin_derive::PINNED_COLLECTION).await? {
        let raw = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::PINNED_COLLECTION,
            &rkey,
        )
        .await?
        .ok_or_else(|| format!("pin {rkey}: listed and not held"))?;
        let blob = String::from_utf8(raw).map_err(|e| format!("pin {rkey}: {e}"))?;
        let json = pin_crypto::decrypt(&key, &blob).map_err(|e| format!("pin {rkey}: {e}"))?;
        #[derive(Deserialize)]
        struct Pinned {
            #[serde(rename = "objectID")]
            object_id: String,
            #[serde(default, rename = "attachmentObjectIDs")]
            attachment_object_ids: Option<Vec<String>>,
        }
        let pin: Pinned = serde_json::from_slice(&json).map_err(|e| format!("pin {rkey}: {e}"))?;
        set.insert(pin.object_id);
        set.extend(pin.attachment_object_ids.into_iter().flatten());
    }
    Ok(set)
}

/// The steps of a delete, in order. Each can run again after a crash:
///
/// 1. RECORD what the post frees — its body and attachments nothing else references — while
///    the manifest still names them. A post already gone records nothing.
/// 2. COMMIT its channel's manifest without it.
/// 3. WITHDRAW every endorsement of this identity's on it and its files: the author's own pin,
///    and any like or repost. Delivery knocks the withdrawals, the directory drops them.
/// 4. Take REPOSTS of it out of this identity's other channels, each a commit.
/// 5. DELETE what step 1 recorded, less anything referenced now: a post or pin made since
///    that holds one of them keeps it. What fails to delete stays recorded for the retry.
async fn delete_post<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::DeletePost {
        channel_id,
        published_at,
        removed,
    } = pending.work.clone();
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let owned = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id);
    let k = owned
        .map(|o| {
            pin_crypto::channel_key_from_base64(&o.record.channel_key)
                .ok_or_else(|| format!("{channel_id}: not a channel key"))
        })
        .transpose()?;

    // A channel deleted since — or never this identity's — holds nothing to take out; what
    // is left is the endorsements and the reposts.
    let manifest = match &k {
        Some(k) => own_manifest(ctx, &channel_id, k).await,
        None => None,
    };
    let item = manifest
        .as_ref()
        .and_then(|m| m.items.iter().find(|i| i.published_at == published_at))
        .cloned();

    // 1. Record.
    let removed = match removed {
        Some(r) => r,
        None => {
            let r = match (&manifest, &item) {
                (Some(m), Some(item)) => {
                    let protected = referenced(ctx, &settings, Some(&channel_id)).await?;
                    let pruned = pin_manifest::delete_item(m, &item.id, &protected, now);
                    Removed {
                        object_ids: pruned.orphaned_object_ids,
                        attachments: item
                            .attachments
                            .iter()
                            .flatten()
                            .filter_map(|a| a.content_hash.clone())
                            .collect(),
                    }
                }
                _ => Removed::default(),
            };
            pending.work = Work::DeletePost {
                channel_id: channel_id.clone(),
                published_at: published_at.clone(),
                removed: Some(r.clone()),
            };
            write_pending(ctx, id, &pending).await?;
            r
        }
    };

    // 2. Commit.
    if let (Some(k), Some(m), Some(item)) = (&k, &manifest, &item) {
        let next = pin_manifest::delete_item(m, &item.id, &HashSet::new(), now).manifest;
        let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(k, &json).await?;
    }

    // 3. Withdraw.
    let mut subjects = vec![pin_crypto::engagement_subject(&channel_id, &published_at)];
    subjects.extend(
        removed
            .attachments
            .iter()
            .map(|hash| pin_crypto::attachment_subject(&channel_id, &published_at, hash)),
    );
    let mut withdrew = false;
    for subject in &subjects {
        for kind in [
            pin_engagement::KIND_PIN,
            pin_engagement::KIND_LIKE,
            pin_engagement::KIND_REPOST,
        ] {
            let rkey = pin_derive::endorse_rkey(kind, subject);
            let held = read_record(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &rkey,
            )
            .await?;
            if held.is_some() {
                delete_record(
                    &ctx.doc,
                    ctx.author_id,
                    pin_derive::ENDORSE_COLLECTION,
                    &rkey,
                )
                .await?;
                withdrew = true;
            }
        }
    }
    if withdrew {
        ctx.asks.deliver();
        ctx.asks.publish_directory();
        ctx.asks.engage();
    }

    // 4. Reposts elsewhere.
    let address = pin_manifest::PortalAddress {
        did_dht: crate::own_did(&ctx.app_key),
        channel_id: channel_id.clone(),
        published_at: published_at.clone(),
        comment: None,
    };
    for other in &settings.own_channels {
        if other.channel_id == channel_id {
            continue;
        }
        let Some(ok) = pin_crypto::channel_key_from_base64(&other.record.channel_key) else {
            continue;
        };
        let Some(m) = own_manifest(ctx, &other.channel_id, &ok).await else {
            continue;
        };
        if !m.reposts.iter().flatten().any(|r| r.address() == address) {
            continue;
        }
        let next = pin_manifest::remove_repost(&m, &address, now);
        let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(&ok, &json).await?;
    }

    // 5. Delete.
    if !removed.object_ids.is_empty() {
        let now_referenced = referenced(ctx, &settings, None).await?;
        let free: Vec<String> = removed
            .object_ids
            .iter()
            .filter(|o| !now_referenced.contains(*o))
            .cloned()
            .collect();
        let failed = ctx.publisher.delete_objects(free).await;
        if !failed.is_empty() {
            pending.work = Work::DeletePost {
                channel_id,
                published_at,
                removed: Some(Removed {
                    object_ids: failed.clone(),
                    attachments: removed.attachments,
                }),
            };
            write_pending(ctx, id, &pending).await?;
            return Err(format!("{} object(s) not deleted yet", failed.len()));
        }
    }
    Ok(())
}

/// How long a failing command waits before its first retry. It doubles with each failure.
/// PROVISIONAL (John, 2026-11-19): a guess, not a measurement.
pub const RETRY_FIRST: Duration = Duration::from_secs(5);

/// The longest a failing command waits between retries, forever. PROVISIONAL (John,
/// 2026-11-19), chosen as "about five minutes" for two reasons: the work is the person's own
/// act, so a fix on the network side should not wait long to be noticed, and a failing
/// attempt costs at most a few requests, so retrying this often is cheap. Revisit once a
/// failing command has been watched live.
pub const RETRY_CAP: Duration = Duration::from_secs(5 * 60);

/// The wait after `failures` failures in a row.
pub fn retry_after(failures: u32) -> Duration {
    let doubled = RETRY_FIRST.saturating_mul(1u32 << failures.saturating_sub(1).min(16));
    doubled.min(RETRY_CAP)
}

/// What a pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingOutcome {
    /// Commands finished, their records gone.
    pub finished: usize,
    /// Commands that failed this pass and wait to retry.
    pub failed: usize,
    /// Commands not due yet, left alone.
    pub waiting: usize,
}

/// One pass: every pending command whose retry is due, in the order the doc lists them.
/// `schedule` is the retry state, memory only: failures in a row, and when it is next due,
/// as a count of passes' `now_secs`.
pub async fn pending_once<P: Publisher>(
    ctx: &PendingContext<P>,
    schedule: &mut HashMap<String, (u32, i64)>,
    now_secs: i64,
    now: &str,
) -> Result<PendingOutcome, String> {
    let mut out = PendingOutcome::default();
    let listed = list_pending(&ctx.doc, &ctx.blobs, ctx.author_id).await?;
    let live: HashSet<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    // A command finished or withdrawn elsewhere has no retry left here.
    schedule.retain(|id, _| live.contains(id.as_str()));
    for (id, pending) in listed {
        if let Some((_, due)) = schedule.get(&id) {
            if *due > now_secs {
                out.waiting += 1;
                continue;
            }
        }
        let last_error = pending.last_error.clone();
        match finish(ctx, &id, pending.clone(), now).await {
            Ok(()) => {
                schedule.remove(&id);
                out.finished += 1;
                log::info!("curator pending: {id} finished");
            }
            Err(e) => {
                let failures = schedule.get(&id).map_or(0, |(f, _)| *f) + 1;
                let wait = retry_after(failures);
                schedule.insert(id.clone(), (failures, now_secs + wait.as_secs() as i64));
                out.failed += 1;
                log::warn!(
                    "curator pending: {id} failed ({failures} in a row), retrying in {}s: {e}",
                    wait.as_secs()
                );
                if last_error.as_deref() != Some(e.as_str()) {
                    // Re-read: the attempt may have advanced the record.
                    let mut held = read_pending(&ctx.doc, &ctx.blobs, ctx.author_id, &id)
                        .await
                        .unwrap_or(pending);
                    held.last_error = Some(e);
                    write_pending(ctx, &id, &held).await?;
                }
            }
        }
    }
    Ok(out)
}

/// Whether a doc event is another instance's pending command arriving. A command accepted
/// here asks the loop itself; one that syncs in is the case nothing here asked about.
fn pending_synced(event: &iroh_docs::engine::LiveEvent) -> bool {
    match event {
        iroh_docs::engine::LiveEvent::InsertRemote { entry, .. } => {
            String::from_utf8_lossy(entry.key()).starts_with(&pin_derive::collection_prefix(
                pin_derive::PENDING_COLLECTION,
            ))
        }
        _ => false,
    }
}

/// Finish pending commands, forever: a pass at start, then whenever a command is accepted
/// here, one syncs in from another instance, or a failed one's retry comes due. With nothing
/// failing it waits on those alone, and `RETRY_CAP` bounds any wait, so a wake missed costs
/// at most that.
pub async fn run_pending_loop<P: Publisher>(
    ctx: PendingContext<P>,
    now_secs: impl Fn() -> i64,
    now_iso: impl Fn() -> String,
    on_pass: impl Fn(&Result<PendingOutcome, String>),
) -> ! {
    use n0_future::StreamExt;

    let asked = ctx.asks.pending_asked();
    let (drain, pump, events) = crate::drain::drain("curator pending");
    match ctx.doc.subscribe().await {
        Ok(stream) => drain.add(Box::pin(stream)),
        Err(e) => log::warn!("curator pending: no doc events ({e}); it wakes when asked alone"),
    }
    let mut events = Some(Box::pin(events));
    let run = async {
        let mut schedule: HashMap<String, (u32, i64)> = HashMap::new();
        loop {
            let outcome = pending_once(&ctx, &mut schedule, now_secs(), &now_iso()).await;
            on_pass(&outcome);
            let wait = schedule
                .values()
                .map(|(_, due)| Duration::from_secs((*due - now_secs()).max(0) as u64))
                .min()
                .unwrap_or(RETRY_CAP)
                .min(RETRY_CAP);
            let asked_now = async {
                asked.wait().await;
            };
            let timeout = async {
                n0_future::time::sleep(wait).await;
            };
            match events.as_mut() {
                Some(stream) => {
                    let synced = async {
                        loop {
                            match stream.next().await {
                                Some(Ok(ev)) if pending_synced(&ev) => return true,
                                Some(_) => continue,
                                None => return false,
                            }
                        }
                    };
                    let ended = n0_future::future::race(
                        async { !synced.await },
                        n0_future::future::race(
                            async {
                                timeout.await;
                                false
                            },
                            async {
                                asked_now.await;
                                false
                            },
                        ),
                    )
                    .await;
                    // A closed stream yields `None` forever; racing it again would spin.
                    if ended {
                        events = None;
                    }
                }
                None => n0_future::future::race(timeout, asked_now).await,
            }
        }
    };
    n0_future::future::race(pump, run).await;
    unreachable!("the pump and the loop both run forever")
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testnet::{Identity, World};

    const NOW: &str = "2026-11-19T12:00:00.000Z";
    /// The post every scenario deletes.
    const POST_AT: &str = "2026-11-01T00:00:00.000Z";
    /// A second post in the same channel, which nothing deletes.
    const KEPT_AT: &str = "2026-11-02T00:00:00.000Z";

    /// Sia, faked: a commit seals the manifest into the doc as the real one records it, and a
    /// delete is remembered. Either can be told to fail.
    #[derive(Clone)]
    struct FakePublisher {
        doc: Doc,
        author_id: AuthorId,
        app_key: [u8; 32],
        state: Arc<Mutex<Faked>>,
    }

    #[derive(Default)]
    struct Faked {
        commits: Vec<String>,
        deleted: Vec<String>,
        /// Commits still to fail before one succeeds.
        failing_commits: usize,
        /// Objects whose delete fails.
        failing_deletes: HashSet<String>,
    }

    impl Publisher for FakePublisher {
        async fn commit(&self, channel_key: &[u8; 32], manifest_json: &str) -> Result<(), String> {
            {
                let mut s = self.state.lock().unwrap();
                if s.failing_commits > 0 {
                    s.failing_commits -= 1;
                    return Err("Sia is not reachable".into());
                }
                s.commits.push(pin_crypto::channel_id(channel_key));
            }
            write_manifest(
                &self.doc,
                self.author_id,
                &self.app_key,
                channel_key,
                manifest_json,
            )
            .await;
            Ok(())
        }

        async fn delete_objects(&self, ids: Vec<String>) -> Vec<String> {
            let mut s = self.state.lock().unwrap();
            let (failed, deleted): (Vec<_>, Vec<_>) = ids
                .into_iter()
                .partition(|id| s.failing_deletes.contains(id));
            s.deleted.extend(deleted);
            failed
        }
    }

    async fn write_manifest(
        doc: &Doc,
        author_id: AuthorId,
        app_key: &[u8; 32],
        k: &[u8; 32],
        json: &str,
    ) {
        let sealed = pin_channel::seal(
            &pin_channel::author_sealing_at(app_key, k, pin_derive::INITIAL_EPOCH, false),
            pin_channel::Kind::Manifest,
            json.as_bytes(),
        )
        .expect("seal");
        write_record(
            doc,
            author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &pin_crypto::channel_id(k),
            sealed.into_bytes(),
        )
        .await
        .expect("write manifest");
    }

    fn manifest(items: serde_json::Value, reposts: Option<serde_json::Value>) -> String {
        let mut m = serde_json::json!({
            "version": 1,
            "name": "A channel",
            "description": "",
            "authorPubkey": "ed25519:testnet",
            "publishedAt": "2026-11-02T00:00:00.000Z",
            "items": items,
        });
        if let Some(r) = reposts {
            m["reposts"] = r;
        }
        m.to_string()
    }

    fn item(object_id: &str, at: &str, attachment: Option<(&str, &str)>) -> serde_json::Value {
        let mut i = serde_json::json!({
            "id": object_id,
            "itemURL": format!("sia://{object_id}"),
            "type": "text",
            "title": "",
            "publishedAt": at,
            "mimeType": "text/markdown",
            "byteSize": 32,
        });
        if let Some((object, hash)) = attachment {
            i["attachments"] = serde_json::json!([{
                "url": format!("sia://{object}"),
                "mimeType": "image/png",
                "byteSize": 64,
                "contentHash": hash,
                "objectID": object,
            }]);
        }
        i
    }

    /// One identity with two channels: `main` holds the post being deleted (body `body`, one
    /// attachment `photo`) and a post that stays; `other` reposts the post.
    struct Scene {
        me: Identity,
        main: [u8; 32],
        other: [u8; 32],
        publisher: FakePublisher,
    }

    impl Scene {
        async fn new() -> Self {
            let world = World::new();
            let me = Identity::new(&world, 7).await;
            let main = me.channel_key();
            let other = pin_derive::hkdf32(&me.app_key, b"pin:testnet-other:v1");
            let channel = |k: &[u8; 32]| {
                serde_json::json!({
                    "channelID": pin_crypto::channel_id(k),
                    "channelKey": pin_crypto::channel_key_to_base64(k),
                    "name": "A channel",
                    "visibility": "public",
                })
            };
            me.set_settings(serde_json::json!({ "myChannels": [channel(&main), channel(&other)] }))
                .await;
            write_manifest(
                &me.doc,
                me.author_id,
                &me.app_key,
                &main,
                &manifest(
                    serde_json::json!([
                        item("kept", KEPT_AT, None),
                        item("body", POST_AT, Some(("photo", "hash-photo"))),
                    ]),
                    None,
                ),
            )
            .await;
            write_manifest(
                &me.doc,
                me.author_id,
                &me.app_key,
                &other,
                &manifest(
                    serde_json::json!([item("elsewhere", KEPT_AT, None)]),
                    Some(serde_json::json!([{
                        "didDht": crate::own_did(&me.app_key),
                        "channelID": pin_crypto::channel_id(&main),
                        "publishedAt": POST_AT,
                        "repostedAt": KEPT_AT,
                    }])),
                ),
            )
            .await;
            let publisher = FakePublisher {
                doc: me.doc.clone(),
                author_id: me.author_id,
                app_key: me.app_key,
                state: Default::default(),
            };
            Scene {
                me,
                main,
                other,
                publisher,
            }
        }

        fn ctx(&self) -> PendingContext<FakePublisher> {
            PendingContext {
                doc: self.me.doc.clone(),
                blobs: self.me.blobs.clone(),
                author_id: self.me.author_id,
                app_key: self.me.app_key,
                asks: Default::default(),
                publisher: self.publisher.clone(),
            }
        }

        fn main_id(&self) -> String {
            pin_crypto::channel_id(&self.main)
        }

        /// Accept a delete of the post, as the command does.
        async fn accept(&self, id: &str) {
            let pending = Pending {
                work: Work::delete_post(&self.main_id(), POST_AT),
                at: NOW.into(),
                last_error: None,
            };
            write_record(
                &self.me.doc,
                self.me.author_id,
                pin_derive::PENDING_COLLECTION,
                &pin_derive::pending_rkey(id),
                serde_json::to_vec(&pending).unwrap(),
            )
            .await
            .unwrap();
        }

        async fn endorse(&self, kind: &str, subject: &str) {
            write_record(
                &self.me.doc,
                self.me.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey(kind, subject),
                b"{}".to_vec(),
            )
            .await
            .unwrap();
        }

        async fn endorsed(&self, kind: &str, subject: &str) -> bool {
            read_record(
                &self.me.doc,
                &self.me.blobs,
                self.me.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey(kind, subject),
            )
            .await
            .unwrap()
            .is_some()
        }

        /// Keep `object` as a library pin.
        async fn pin(&self, object: &str) {
            let sealed = pin_crypto::encrypt(
                &pin_derive::pinned_key(&self.me.app_key),
                &serde_json::to_vec(&serde_json::json!({ "objectID": object })).unwrap(),
            )
            .unwrap();
            write_record(
                &self.me.doc,
                self.me.author_id,
                pin_derive::PINNED_COLLECTION,
                &format!("lib-{object}"),
                sealed.into_bytes(),
            )
            .await
            .unwrap();
        }

        async fn manifest_of(&self, k: &[u8; 32]) -> pin_manifest::ChannelManifest {
            own_manifest(&self.ctx(), &pin_crypto::channel_id(k), k)
                .await
                .expect("manifest")
        }

        async fn pending(&self) -> Vec<(String, Pending)> {
            list_pending(&self.me.doc, &self.me.blobs, self.me.author_id)
                .await
                .unwrap()
        }

        fn deleted(&self) -> Vec<String> {
            let mut d = self.publisher.state.lock().unwrap().deleted.clone();
            d.sort();
            d
        }
    }

    async fn pass(
        scene: &Scene,
        schedule: &mut HashMap<String, (u32, i64)>,
        secs: i64,
    ) -> PendingOutcome {
        pending_once(&scene.ctx(), schedule, secs, NOW)
            .await
            .unwrap()
    }

    fn recorded(pending: &Pending) -> Vec<String> {
        let Work::DeletePost { removed, .. } = &pending.work;
        removed.clone().expect("recorded").object_ids
    }

    #[tokio::test]
    async fn a_delete_takes_the_post_down_everywhere_and_finishes() {
        let s = Scene::new().await;
        let subject = pin_crypto::engagement_subject(&s.main_id(), POST_AT);
        let file = pin_crypto::attachment_subject(&s.main_id(), POST_AT, "hash-photo");
        s.endorse(pin_engagement::KIND_PIN, &subject).await;
        s.endorse(pin_engagement::KIND_LIKE, &subject).await;
        s.endorse(pin_engagement::KIND_PIN, &file).await;
        let kept = pin_crypto::engagement_subject(&s.main_id(), KEPT_AT);
        s.endorse(pin_engagement::KIND_PIN, &kept).await;
        s.accept("c1").await;

        let out = pass(&s, &mut HashMap::new(), 0).await;
        assert_eq!(
            out,
            PendingOutcome {
                finished: 1,
                ..Default::default()
            }
        );

        let main = s.manifest_of(&s.main).await;
        assert_eq!(
            main.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["kept"]
        );
        assert!(
            s.manifest_of(&s.other).await.reposts.is_none(),
            "the repost elsewhere is gone"
        );
        assert!(!s.endorsed(pin_engagement::KIND_PIN, &subject).await);
        assert!(!s.endorsed(pin_engagement::KIND_LIKE, &subject).await);
        assert!(
            !s.endorsed(pin_engagement::KIND_PIN, &file).await,
            "the file's own pin too"
        );
        assert!(
            s.endorsed(pin_engagement::KIND_PIN, &kept).await,
            "the other post's stays"
        );
        assert_eq!(s.deleted(), ["body", "photo"]);
        assert!(
            s.pending().await.is_empty(),
            "the record is gone once finished"
        );
    }

    #[tokio::test]
    async fn what_another_post_or_a_pin_references_is_not_deleted() {
        let s = Scene::new().await;
        // The photo is also kept as a library pin, and the body is also another channel's.
        s.pin("photo").await;
        write_manifest(
            &s.me.doc,
            s.me.author_id,
            &s.me.app_key,
            &s.other,
            &manifest(serde_json::json!([item("body", KEPT_AT, None)]), None),
        )
        .await;
        s.accept("c1").await;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert!(s.deleted().is_empty(), "{:?}", s.deleted());
    }

    #[tokio::test]
    async fn a_failed_commit_keeps_what_it_recorded_and_the_retry_frees_it() {
        let s = Scene::new().await;
        s.publisher.state.lock().unwrap().failing_commits = 1;
        s.accept("c1").await;
        let mut schedule = HashMap::new();

        let out = pass(&s, &mut schedule, 0).await;
        assert_eq!(
            out,
            PendingOutcome {
                failed: 1,
                ..Default::default()
            }
        );
        let (_, held) = s.pending().await.remove(0);
        assert_eq!(held.last_error.as_deref(), Some("Sia is not reachable"));
        assert_eq!(
            recorded(&held),
            ["body", "photo"],
            "recorded before the commit"
        );
        assert_eq!(
            s.manifest_of(&s.main).await.items.len(),
            2,
            "still in its channel"
        );

        // Not due yet: left alone.
        let out = pass(&s, &mut schedule, 1).await;
        assert_eq!(
            out,
            PendingOutcome {
                waiting: 1,
                ..Default::default()
            }
        );

        let out = pass(&s, &mut schedule, RETRY_FIRST.as_secs() as i64).await;
        assert_eq!(out.finished, 1);
        assert_eq!(s.deleted(), ["body", "photo"]);
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn a_reference_made_after_recording_still_protects() {
        let s = Scene::new().await;
        s.publisher.state.lock().unwrap().failing_commits = 1;
        s.accept("c1").await;
        let mut schedule = HashMap::new();
        assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
        assert_eq!(recorded(&s.pending().await[0].1), ["body", "photo"]);

        // Before the retry the photo is pinned, which must keep it.
        s.pin("photo").await;
        assert_eq!(pass(&s, &mut schedule, 10_000).await.finished, 1);
        assert_eq!(s.deleted(), ["body"]);
    }

    #[tokio::test]
    async fn an_object_that_will_not_delete_stays_recorded_alone() {
        let s = Scene::new().await;
        s.publisher
            .state
            .lock()
            .unwrap()
            .failing_deletes
            .insert("photo".into());
        s.accept("c1").await;
        let mut schedule = HashMap::new();
        assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
        assert_eq!(
            recorded(&s.pending().await[0].1),
            ["photo"],
            "only what failed"
        );
        assert_eq!(s.deleted(), ["body"]);

        s.publisher.state.lock().unwrap().failing_deletes.clear();
        assert_eq!(pass(&s, &mut schedule, 10_000).await.finished, 1);
        assert_eq!(s.deleted(), ["body", "photo"]);
    }

    #[tokio::test]
    async fn a_delete_finished_once_does_nothing_the_second_time() {
        let s = Scene::new().await;
        s.accept("c1").await;
        pass(&s, &mut HashMap::new(), 0).await;
        let commits = s.publisher.state.lock().unwrap().commits.len();
        // The same command again: a resend, say, after the record was gone.
        s.accept("c1").await;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert_eq!(
            s.publisher.state.lock().unwrap().commits.len(),
            commits,
            "no commit"
        );
        assert_eq!(s.deleted(), ["body", "photo"], "nothing deleted twice");
    }

    #[tokio::test]
    async fn a_resent_command_does_not_reset_its_progress() {
        let s = Scene::new().await;
        s.publisher.state.lock().unwrap().failing_commits = 1;
        let ctx = crate::GestureContext {
            doc: s.me.doc.clone(),
            blobs: s.me.blobs.clone(),
            author_id: s.me.author_id,
            app_key: s.me.app_key,
            asks: Default::default(),
        };
        let request = serde_json::json!({
            "id": "c1",
            "command": { "verb": "delete-post", "channelID": s.main_id(), "publishedAt": POST_AT },
        })
        .to_string();
        let answer: serde_json::Value =
            serde_json::from_str(&crate::api::call(&ctx, &request, NOW).await).unwrap();
        assert_eq!(answer["ok"], serde_json::Value::Null, "{answer}");
        let mut schedule = HashMap::new();
        assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);

        crate::api::call(&ctx, &request, NOW).await;
        assert_eq!(
            recorded(&s.pending().await[0].1),
            ["body", "photo"],
            "the resend left the record alone"
        );
    }

    #[tokio::test]
    async fn a_delete_of_a_channel_not_owned_is_refused() {
        let s = Scene::new().await;
        let ctx = crate::GestureContext {
            doc: s.me.doc.clone(),
            blobs: s.me.blobs.clone(),
            author_id: s.me.author_id,
            app_key: s.me.app_key,
            asks: Default::default(),
        };
        let request = serde_json::json!({
            "id": "c1",
            "command": { "verb": "delete-post", "channelID": "nope", "publishedAt": POST_AT },
        })
        .to_string();
        let answer: serde_json::Value =
            serde_json::from_str(&crate::api::call(&ctx, &request, NOW).await).unwrap();
        assert_eq!(answer["error"]["kind"], "not-found", "{answer}");
        assert!(s.pending().await.is_empty());
    }

    /// The loop, driven: a command accepted without an ask waits (the loop has gone idle on
    /// its cap), and the ask that accepting one makes wakes it. The second half is what stops
    /// the first passing for a loop that has died.
    #[tokio::test]
    async fn the_loop_finishes_a_command_when_asked_and_not_before() {
        let s = Scene::new().await;
        let ctx = s.ctx();
        let asks = ctx.asks.clone();
        let (tx, rx) = async_channel::unbounded::<PendingOutcome>();
        let looping = run_pending_loop(
            ctx,
            || 0,
            || NOW.to_string(),
            move |out| {
                if let Ok(o) = out {
                    let _ = tx.try_send(o.clone());
                }
            },
        );
        let driving = async {
            // The pass at start, over nothing.
            assert_eq!(rx.recv().await.unwrap(), PendingOutcome::default());

            s.accept("c1").await;
            let quiet =
                tokio::time::timeout(std::time::Duration::from_millis(300), rx.recv()).await;
            assert!(
                quiet.is_err(),
                "a local write alone does not wake it: {quiet:?}"
            );
            assert_eq!(s.pending().await.len(), 1);

            asks.finish_pending();
            let woke = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .expect("an ask wakes it")
                .unwrap();
            assert_eq!(woke.finished, 1);
            assert!(s.pending().await.is_empty());
        };
        tokio::select! {
            _ = looping => unreachable!(),
            _ = driving => {}
        }
    }

    #[test]
    fn the_retry_doubles_to_its_cap() {
        assert_eq!(retry_after(1), RETRY_FIRST);
        assert_eq!(retry_after(2), RETRY_FIRST * 2);
        assert_eq!(retry_after(4), RETRY_FIRST * 8);
        assert_eq!(retry_after(7), RETRY_CAP);
        assert_eq!(retry_after(u32::MAX), RETRY_CAP);
    }
}
