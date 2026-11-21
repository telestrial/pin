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
//!
//! A command can carry files the person picked, which exist only on the device that staged
//! them (`crate::staging`) until they reach Sia. The record names that device, and every
//! other instance leaves that step alone and says it is waiting; once the upload is recorded,
//! any instance can finish the rest.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::staging::{StagedReader, Staging};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::{delete_record, list_rkeys, read_record, write_record};

/// A pending command as the doc holds it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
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
    /// Set by a `cancel`. The loop then gives back what the command made and drops it, and
    /// no later write of the record unsets it (`write_pending`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
}

/// The work a pending command stands for. Tagged `verb`, as the command that made it is.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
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
    /// Publish a post to some of this identity's channels.
    PublishPost {
        #[serde(rename = "channelIDs")]
        channel_ids: Vec<String>,
        /// The words, as typed. May be empty when there are files.
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facets: Option<Vec<pin_manifest::Facet>>,
        /// The post's files, in the order they show.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<PostFile>,
        /// The post's identity, minted when the command was accepted: the moment it was
        /// published, and with its channel the address of everything said about it.
        #[serde(rename = "publishedAt")]
        published_at: String,
        /// The staging store holding the picked files (`Staging::device`), while any are to
        /// upload. Absent for a post with none, which any instance can upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// The item as uploaded, recorded before any channel is committed to: the upload is
        /// the step that cannot be repeated without paying for it twice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<pin_manifest::ItemRef>,
    },
}

/// One of a post's files: picked and staged on a device, or already on Sia (a library item
/// attached as it is).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "from", rename_all = "kebab-case")]
pub enum PostFile {
    Staged {
        #[serde(rename = "stagedID")]
        staged_id: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
    },
    /// Something already in this identity's scope — a library item — named where it stands.
    /// Never this command's to delete.
    Held(pin_manifest::AttachmentRef),
    /// A file uploaded for this post before it was accepted (`uploads::Uploads`). Made for
    /// it, so a cancel gives it back.
    Uploaded(pin_manifest::AttachmentRef),
}

/// What a deleted post leaves to clean up once it is out of its manifest.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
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

    /// The staged files this work names, while its upload is still to do.
    pub fn staged(&self) -> Vec<&str> {
        match self {
            Work::PublishPost {
                files, item: None, ..
            } => files
                .iter()
                .filter_map(|f| match f {
                    PostFile::Staged { staged_id, .. } => Some(staged_id.as_str()),
                    PostFile::Held(_) | PostFile::Uploaded(_) => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// What the pending loop needs of Sia: uploading, committing an owned manifest, and deleting
/// objects. Generic rather than `dyn` for the reason `net::Network` is.
pub trait Publisher {
    /// Upload each reader as its own object, packed into shared slabs. Answers in input
    /// order, each with the size and content hash of what was read. `on_shard` is called
    /// once per shard sent.
    fn upload(
        &self,
        readers: Vec<StagedReader>,
        on_shard: Option<pin_sia::ShardCallback>,
    ) -> impl Future<Output = Result<Vec<pin_sia::Uploaded>, String>>;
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

impl SiaPublisher {
    /// Sia, for the identity a call runs as.
    pub fn new(ctx: &crate::GestureContext, sia: Arc<pin_sia::Session>) -> Self {
        SiaPublisher(crate::OwnManifestContext {
            doc: ctx.doc.clone(),
            blobs: ctx.blobs.clone(),
            author_id: ctx.author_id,
            app_key: ctx.app_key,
            sia,
            asks: ctx.asks.clone(),
        })
    }
}

impl Publisher for SiaPublisher {
    async fn upload(
        &self,
        readers: Vec<StagedReader>,
        on_shard: Option<pin_sia::ShardCallback>,
    ) -> Result<Vec<pin_sia::Uploaded>, String> {
        self.0.sia.upload_readers_packed(readers, on_shard).await
    }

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
    /// This device's staged files, where it has a store: what a command's upload reads.
    pub staging: Option<Arc<Staging>>,
}

impl<P: Publisher> PendingContext<P> {
    /// The store holding `device`'s staged files, when that device is this one.
    fn staging_of(&self, device: Option<&str>) -> Option<&Staging> {
        self.staging
            .as_deref()
            .filter(|s| device == Some(s.device()))
    }

    fn gestures(&self) -> crate::GestureContext {
        crate::GestureContext {
            doc: self.doc.clone(),
            blobs: self.blobs.clone(),
            author_id: self.author_id,
            app_key: self.app_key,
            asks: self.asks.clone(),
        }
    }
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

/// Write a pending record back, keeping a cancel that landed since it was read: a pass that
/// read the record before the cancel and writes its progress after must not undo it.
async fn write_pending<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    pending: &Pending,
) -> Result<(), String> {
    let mut pending = pending.clone();
    if !pending.cancelled {
        pending.cancelled = cancelled_now(ctx, id).await;
    }
    let json = serde_json::to_vec(&pending).map_err(|e| format!("encode pending: {e}"))?;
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
    if pending.cancelled {
        cancel(ctx, &pending).await?;
    } else {
        match &pending.work {
            Work::DeletePost { .. } => delete_post(ctx, id, pending, now).await?,
            Work::PublishPost { .. } => publish_post(ctx, id, pending, now).await?,
        }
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
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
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

/// A pending record's bytes with `cancelled` set, or `None` when they do not read as one.
/// What `cancel` writes, here so the integration tier's map applies the same rule.
pub fn cancelled_record(raw: &[u8]) -> Option<Vec<u8>> {
    let mut pending: Pending = serde_json::from_slice(raw).ok()?;
    pending.cancelled = true;
    serde_json::to_vec(&pending).ok()
}

/// Whether the command's record says it has been cancelled since it was read.
async fn cancelled_now<P: Publisher>(ctx: &PendingContext<P>, id: &str) -> bool {
    read_pending(&ctx.doc, &ctx.blobs, ctx.author_id, id)
        .await
        .is_some_and(|p| p.cancelled)
}

/// Give back what a cancelled command made. A publish: the objects its upload made — the
/// words and the picked files, never a library item it named — unless its post reached a
/// channel before the cancel did, in which case it stays published and the cancel is only
/// dropped (deleting it is a delete). Its staged files are released here when they are
/// here, and otherwise by their device once nothing names them (`Staging::unused`).
/// A delete is refused a cancel when asked, so one here has nothing to give back.
async fn cancel<P: Publisher>(ctx: &PendingContext<P>, pending: &Pending) -> Result<(), String> {
    let Work::PublishPost {
        channel_ids,
        files,
        published_at,
        device,
        item,
        ..
    } = &pending.work
    else {
        return Ok(());
    };
    if let Some(here) = ctx.staging_of(device.as_deref()) {
        for file in files {
            if let PostFile::Staged { staged_id, .. } = file {
                here.remove(staged_id).await?;
            }
        }
    }
    // Uploaded before the command was accepted, so made for it whether or not its own upload
    // has run.
    let uploaded: Vec<String> = files
        .iter()
        .filter_map(|f| match f {
            PostFile::Uploaded(a) => a.object_id.clone(),
            _ => None,
        })
        .collect();
    let Some(item) = item else {
        return give_back(ctx, uploaded).await;
    };
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    for owned in settings
        .own_channels
        .iter()
        .filter(|c| channel_ids.contains(&c.channel_id))
    {
        let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
            .ok_or_else(|| format!("{}: not a channel key", owned.channel_id))?;
        let manifest = own_manifest(ctx, &owned.channel_id, &k)
            .await
            .ok_or_else(|| format!("{}: manifest will not open", owned.channel_id))?;
        if manifest
            .items
            .iter()
            .any(|i| &i.published_at == published_at)
        {
            log::info!(
                "curator pending: a cancelled post reached {} first; it stays published",
                owned.channel_id
            );
            return Ok(());
        }
    }
    let mut made = vec![item.id.clone()];
    for (file, attachment) in files.iter().zip(item.attachments.iter().flatten()) {
        if let (PostFile::Staged { .. } | PostFile::Uploaded(_), Some(object)) =
            (file, &attachment.object_id)
        {
            made.push(object.clone());
        }
    }
    give_back(ctx, made).await
}

/// Delete what a cancelled command made.
async fn give_back<P: Publisher>(ctx: &PendingContext<P>, made: Vec<String>) -> Result<(), String> {
    if made.is_empty() {
        return Ok(());
    }
    let failed = ctx.publisher.delete_objects(made).await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} uploaded object(s) not deleted yet",
            failed.len()
        ))
    }
}

/// What a waiting command says while the device holding its files is not this one.
pub const WAITING_ON_DEVICE: &str = "waiting on the device that holds its files";

/// The steps of a publish, in order. Each can run again after a crash:
///
/// 1. UPLOAD the picked files and the words, in one packed upload, and record the item —
///    only on the device holding the files, when there are any. A crash between the upload
///    and the record pays for the upload again; nothing else here can be lost.
/// 2. COMMIT each chosen channel's manifest with the item, recording each as done, and write
///    this identity's own pin of the post there: the author is pin #1 on their own post. A
///    channel whose manifest already holds the post is not committed again.
/// 3. RELEASE the staged files, on the device holding them.
async fn publish_post<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::PublishPost {
        channel_ids,
        body,
        facets,
        files,
        published_at,
        device,
        item,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;

    // 1. Upload.
    let item = match item {
        Some(item) => item,
        None => {
            let staged = pending.work.staged();
            let mut readers = Vec::with_capacity(files.len() + 1);
            if !staged.is_empty() {
                let here = ctx.staging_of(device.as_deref()).ok_or(WAITING_ON_DEVICE)?;
                for staged_id in staged {
                    readers.push(here.reader(staged_id).await?);
                }
            }
            // An empty body uploads as one space: Sia refuses an empty object (the day-0
            // probe), and a reader reads the words from `summary`, never from here.
            let words = if body.is_empty() {
                b" ".to_vec()
            } else {
                body.clone().into_bytes()
            };
            readers.push(StagedReader::from_bytes(words));
            let uploaded = ctx.publisher.upload(readers, None).await?;
            let (words, uploaded_files) =
                uploaded.split_last().ok_or("the upload answered nothing")?;
            let mut uploaded_files = uploaded_files.iter();
            let mut attachments = Vec::with_capacity(files.len());
            for file in &files {
                attachments.push(match file {
                    PostFile::Held(held) | PostFile::Uploaded(held) => held.clone(),
                    PostFile::Staged {
                        mime_type,
                        filename,
                        ..
                    } => {
                        let u = uploaded_files
                            .next()
                            .ok_or("the upload answered too few objects")?;
                        pin_manifest::AttachmentRef {
                            url: u.item_url.clone(),
                            mime_type: mime_type.clone(),
                            filename: filename.clone(),
                            byte_size: u.byte_size,
                            content_hash: Some(u.content_hash.clone()),
                            object_id: Some(u.id.clone()),
                        }
                    }
                });
            }
            let item = pin_manifest::build_item_ref(
                &pin_manifest::UploadedItem {
                    id: words.id.clone(),
                    item_url: words.item_url.clone(),
                    byte_size: words.byte_size,
                    content_hash: words.content_hash.clone(),
                },
                pin_manifest::ItemDraft {
                    type_: Some(pin_manifest::ItemType::Text),
                    summary: Some(body.clone()),
                    mime_type: "text/markdown".into(),
                    attachments: (!attachments.is_empty()).then_some(attachments),
                    facets: facets.clone(),
                    ..Default::default()
                },
                &published_at,
            );
            if let Work::PublishPost { item: slot, .. } = &mut pending.work {
                *slot = Some(item.clone());
            }
            write_pending(ctx, id, &pending).await?;
            item
        }
    };

    // 2. Commit. A channel's own manifest says whether it holds the post, so a commit that
    // landed before a crash is not made again and nothing else needs recording. A cancel
    // that has landed meanwhile is honoured before every commit.
    let own_did = crate::own_did(&ctx.app_key);
    for channel_id in &channel_ids {
        if cancelled_now(ctx, id).await {
            let mut cancelled = pending.clone();
            cancelled.cancelled = true;
            if let Work::PublishPost { item: slot, .. } = &mut cancelled.work {
                *slot = Some(item.clone());
            }
            return cancel(ctx, &cancelled).await;
        }
        let Some(owned) = settings
            .own_channels
            .iter()
            .find(|c| &c.channel_id == channel_id)
        else {
            // Deleted since the post was accepted: nowhere to publish it there.
            log::warn!("curator pending: {id}: {channel_id} is no longer this identity's");
            continue;
        };
        let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
            .ok_or_else(|| format!("{channel_id}: not a channel key"))?;
        let manifest = own_manifest(ctx, channel_id, &k)
            .await
            .ok_or_else(|| format!("{channel_id}: manifest will not open"))?;
        if !manifest
            .items
            .iter()
            .any(|i| i.published_at == item.published_at)
        {
            let next = pin_manifest::append_item(&manifest, item.clone(), now);
            let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
            ctx.publisher.commit(&k, &json).await?;
        }
        // A public channel's record names its author, so it can be followed back to the
        // post; any other names nothing, or it would give the channel away.
        let reference = (manifest.visibility == Some(pin_manifest::ChannelVisibility::Public))
            .then_some(own_did.as_str());
        crate::gesture::endorse(
            &ctx.gestures(),
            pin_engagement::KIND_PIN,
            &crate::gesture::Endorsed::Post {
                channel_id: channel_id.clone(),
                published_at: item.published_at.clone(),
                attachment: None,
            },
            item.content_hash.as_deref().unwrap_or_default(),
            reference,
            now,
        )
        .await?;
    }

    // 3. Release.
    if let Some(here) = ctx.staging_of(device.as_deref()) {
        for file in &files {
            if let PostFile::Staged { staged_id, .. } = file {
                here.remove(staged_id).await?;
            }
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
    if let Some(staging) = &ctx.staging {
        let named: HashSet<String> = listed
            .iter()
            .flat_map(|(_, p)| p.work.staged())
            .map(str::to_string)
            .collect();
        match staging.unused(&named).await {
            Ok(unused) => {
                for staged_id in &unused {
                    if let Err(e) = staging.remove(staged_id).await {
                        log::warn!("curator pending: staged file {staged_id} not removed: {e}");
                    }
                }
                if !unused.is_empty() {
                    log::info!(
                        "curator pending: released {} unused staged file(s)",
                        unused.len()
                    );
                }
            }
            Err(e) => log::warn!("curator pending: staged files not listed: {e}"),
        }
    }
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
        blobs: Store,
        author_id: AuthorId,
        app_key: [u8; 32],
        state: Arc<Mutex<Faked>>,
    }

    #[derive(Default)]
    struct Faked {
        commits: Vec<String>,
        deleted: Vec<String>,
        /// Every upload, each the bytes of its objects in order.
        uploads: Vec<Vec<Vec<u8>>>,
        /// Uploads still to fail before one succeeds.
        failing_uploads: usize,
        /// A channel whose commits fail, while set.
        failing_channel: Option<String>,
        /// A command to cancel as soon as one commit lands: a cancel arriving mid-pass.
        cancel_after_commit: Option<String>,
        /// Commits still to fail before one succeeds.
        failing_commits: usize,
        /// Objects whose delete fails.
        failing_deletes: HashSet<String>,
    }

    impl Publisher for FakePublisher {
        async fn upload(
            &self,
            readers: Vec<StagedReader>,
            on_shard: Option<pin_sia::ShardCallback>,
        ) -> Result<Vec<pin_sia::Uploaded>, String> {
            use tokio::io::AsyncReadExt;
            if {
                let mut s = self.state.lock().unwrap();
                let fail = s.failing_uploads > 0;
                s.failing_uploads = s.failing_uploads.saturating_sub(1);
                fail
            } {
                return Err("Sia is not reachable".into());
            }
            let mut objects = Vec::new();
            for mut reader in readers {
                let mut bytes = Vec::new();
                reader
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                objects.push(bytes);
                // One "shard" per object: enough for a test to see progress reported.
                if let Some(cb) = &on_shard {
                    cb();
                }
            }
            let mut s = self.state.lock().unwrap();
            let n = s.uploads.len();
            let out = objects
                .iter()
                .enumerate()
                .map(|(i, bytes)| pin_sia::Uploaded {
                    id: format!("up{n}-{i}"),
                    item_url: format!("sia://up{n}-{i}"),
                    byte_size: bytes.len() as u64,
                    content_hash: pin_crypto::content_hash(bytes),
                })
                .collect();
            s.uploads.push(objects);
            Ok(out)
        }

        async fn commit(&self, channel_key: &[u8; 32], manifest_json: &str) -> Result<(), String> {
            {
                let mut s = self.state.lock().unwrap();
                if s.failing_commits > 0 {
                    s.failing_commits -= 1;
                    return Err("Sia is not reachable".into());
                }
                if s.failing_channel.as_deref() == Some(&pin_crypto::channel_id(channel_key)) {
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
            let cancel = self.state.lock().unwrap().cancel_after_commit.take();
            if let Some(id) = cancel {
                let rkey = pin_derive::pending_rkey(&id);
                let raw = read_record(
                    &self.doc,
                    &self.blobs,
                    self.author_id,
                    pin_derive::PENDING_COLLECTION,
                    &rkey,
                )
                .await
                .unwrap()
                .unwrap();
                write_record(
                    &self.doc,
                    self.author_id,
                    pin_derive::PENDING_COLLECTION,
                    &rkey,
                    cancelled_record(&raw).unwrap(),
                )
                .await
                .unwrap();
            }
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
                blobs: me.blobs.clone(),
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
                staging: None,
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
                cancelled: false,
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
        let Work::DeletePost { removed, .. } = &pending.work else {
            panic!("not a delete")
        };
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

    /// When every publish scenario is published.
    const PUBLISHED_AT: &str = "2026-11-20T09:00:00.000Z";

    fn publish(
        channels: &[[u8; 32]],
        body: &str,
        files: Vec<PostFile>,
        device: Option<&str>,
    ) -> Work {
        Work::PublishPost {
            channel_ids: channels.iter().map(pin_crypto::channel_id).collect(),
            body: body.into(),
            facets: None,
            files,
            published_at: PUBLISHED_AT.into(),
            device: device.map(str::to_string),
            item: None,
        }
    }

    impl Scene {
        async fn accept_work(&self, id: &str, work: Work) {
            let pending = Pending {
                work,
                at: NOW.into(),
                last_error: None,
                cancelled: false,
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

        fn ctx_with(&self, staging: &Arc<Staging>) -> PendingContext<FakePublisher> {
            PendingContext {
                staging: Some(staging.clone()),
                ..self.ctx()
            }
        }

        fn uploads(&self) -> Vec<Vec<Vec<u8>>> {
            self.publisher.state.lock().unwrap().uploads.clone()
        }

        fn commits(&self) -> Vec<String> {
            self.publisher.state.lock().unwrap().commits.clone()
        }

        /// The published post in a channel, if it is there.
        async fn published_in(&self, k: &[u8; 32]) -> Option<pin_manifest::ItemRef> {
            self.manifest_of(k)
                .await
                .items
                .into_iter()
                .find(|i| i.published_at == PUBLISHED_AT)
        }
    }

    async fn staged(staging: &Staging, bytes: &[u8]) -> String {
        let begun = staging.begin().await.unwrap();
        staging.append(&begun.staged_id, bytes).await.unwrap();
        staging.end(&begun.staged_id).await.unwrap();
        begun.staged_id
    }

    fn staged_file(staged_id: &str, filename: &str) -> PostFile {
        PostFile::Staged {
            staged_id: staged_id.into(),
            mime_type: "image/png".into(),
            filename: Some(filename.into()),
        }
    }

    async fn pass_with(
        ctx: &PendingContext<FakePublisher>,
        schedule: &mut HashMap<String, (u32, i64)>,
        secs: i64,
    ) -> PendingOutcome {
        pending_once(ctx, schedule, secs, NOW).await.unwrap()
    }

    #[tokio::test]
    async fn a_post_of_words_is_uploaded_committed_and_pinned_by_its_author() {
        let s = Scene::new().await;
        s.accept_work("p1", publish(&[s.main], "hello", vec![], None))
            .await;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

        assert_eq!(s.uploads(), vec![vec![b"hello".to_vec()]]);
        let item = s.published_in(&s.main).await.expect("in its channel");
        assert_eq!(item.summary.as_deref(), Some("hello"));
        assert_eq!(item.id, "up0-0");
        assert_eq!(item.content_hash, Some(pin_crypto::content_hash(b"hello")));
        assert!(
            s.endorsed(
                pin_engagement::KIND_PIN,
                &pin_crypto::engagement_subject(&s.main_id(), PUBLISHED_AT)
            )
            .await,
            "the author is pin #1 on their own post"
        );
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn an_empty_body_uploads_as_one_space_and_reads_as_empty() {
        let s = Scene::new().await;
        let staging = Arc::new(Staging::memory());
        let photo = staged(&staging, b"photo").await;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "",
                vec![staged_file(&photo, "a.png")],
                Some(staging.device()),
            ),
        )
        .await;
        assert_eq!(
            pass_with(&s.ctx_with(&staging), &mut HashMap::new(), 0)
                .await
                .finished,
            1
        );
        assert_eq!(s.uploads()[0][1], b" ");
        assert_eq!(
            s.published_in(&s.main).await.unwrap().summary.as_deref(),
            Some("")
        );
    }

    #[tokio::test]
    async fn staged_files_upload_in_order_with_the_words_and_are_released() {
        let s = Scene::new().await;
        let staging = Arc::new(Staging::memory());
        let first = staged(&staging, b"first file").await;
        let second = staged(&staging, b"second").await;
        let held = pin_manifest::AttachmentRef {
            url: "sia://library".into(),
            mime_type: "audio/mpeg".into(),
            filename: Some("song.mp3".into()),
            byte_size: 9,
            content_hash: Some("hash-song".into()),
            object_id: Some("library".into()),
        };
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "with files",
                vec![
                    staged_file(&first, "one.png"),
                    PostFile::Held(held.clone()),
                    staged_file(&second, "two.png"),
                ],
                Some(staging.device()),
            ),
        )
        .await;
        assert_eq!(
            pass_with(&s.ctx_with(&staging), &mut HashMap::new(), 0)
                .await
                .finished,
            1
        );

        assert_eq!(
            s.uploads(),
            vec![vec![
                b"first file".to_vec(),
                b"second".to_vec(),
                b"with files".to_vec()
            ]],
            "the files in order, the words last, the library item not uploaded"
        );
        let item = s.published_in(&s.main).await.unwrap();
        let attachments = item.attachments.unwrap();
        assert_eq!(
            attachments
                .iter()
                .map(|a| a.url.as_str())
                .collect::<Vec<_>>(),
            ["sia://up0-0", "sia://library", "sia://up0-1"]
        );
        assert_eq!(attachments[0].filename.as_deref(), Some("one.png"));
        assert_eq!(attachments[0].byte_size, 10);
        assert_eq!(attachments[0].object_id.as_deref(), Some("up0-0"));
        assert_eq!(attachments[1], held);
        assert_eq!(item.id, "up0-2");
        assert!(
            staging.finished().await.unwrap().is_empty(),
            "the staged files are released"
        );
    }

    #[tokio::test]
    async fn files_on_another_device_wait_for_it_and_it_finishes_them() {
        let s = Scene::new().await;
        let holder = Arc::new(Staging::memory());
        let elsewhere = Arc::new(Staging::memory());
        let photo = staged(&holder, b"photo").await;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "hi",
                vec![staged_file(&photo, "a.png")],
                Some(holder.device()),
            ),
        )
        .await;

        for ctx in [s.ctx(), s.ctx_with(&elsewhere)] {
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.failed, 1);
        }
        assert!(s.uploads().is_empty());
        assert_eq!(
            s.pending().await[0].1.last_error.as_deref(),
            Some(WAITING_ON_DEVICE)
        );

        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .finished,
            1
        );
        assert!(s.published_in(&s.main).await.is_some());
    }

    #[tokio::test]
    async fn once_uploaded_any_device_finishes_and_nothing_is_uploaded_twice() {
        let s = Scene::new().await;
        let holder = Arc::new(Staging::memory());
        let photo = staged(&holder, b"photo").await;
        s.publisher.state.lock().unwrap().failing_commits = 1;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "hi",
                vec![staged_file(&photo, "a.png")],
                Some(holder.device()),
            ),
        )
        .await;
        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .failed,
            1
        );
        assert_eq!(s.uploads().len(), 1);

        // The holder went away; another instance finishes from the recorded upload.
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert_eq!(s.uploads().len(), 1, "not uploaded again");
        assert!(s.published_in(&s.main).await.is_some());
    }

    #[tokio::test]
    async fn a_failed_upload_records_nothing_and_the_retry_uploads() {
        let s = Scene::new().await;
        s.publisher.state.lock().unwrap().failing_uploads = 1;
        s.accept_work("p1", publish(&[s.main], "hi", vec![], None))
            .await;
        let mut schedule = HashMap::new();
        assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
        let (_, held) = s.pending().await.remove(0);
        assert!(matches!(held.work, Work::PublishPost { item: None, .. }));
        assert_eq!(pass(&s, &mut schedule, 10_000).await.finished, 1);
        assert_eq!(s.uploads().len(), 1);
    }

    #[tokio::test]
    async fn a_channel_done_is_not_committed_again_when_the_next_fails() {
        let s = Scene::new().await;
        s.accept_work("p1", publish(&[s.main, s.other], "both", vec![], None))
            .await;
        let other = pin_crypto::channel_id(&s.other);
        s.publisher.state.lock().unwrap().failing_channel = Some(other.clone());
        let mut schedule = HashMap::new();
        assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
        assert_eq!(s.commits(), [s.main_id()]);

        s.publisher.state.lock().unwrap().failing_channel = None;
        assert_eq!(pass(&s, &mut schedule, 10_000).await.finished, 1);
        assert_eq!(
            s.commits(),
            [s.main_id(), pin_crypto::channel_id(&s.other)],
            "main not committed again"
        );
        assert!(s.published_in(&s.other).await.is_some());
    }

    impl Scene {
        fn gestures(&self) -> crate::GestureContext {
            crate::GestureContext {
                doc: self.me.doc.clone(),
                blobs: self.me.blobs.clone(),
                author_id: self.me.author_id,
                app_key: self.me.app_key,
                asks: Default::default(),
            }
        }

        async fn call(&self, staging: &Staging, command: serde_json::Value) -> serde_json::Value {
            let request = serde_json::json!({ "id": "p1", "command": command }).to_string();
            serde_json::from_str(
                &crate::api::call_here(
                    &self.gestures(),
                    crate::api::Here {
                        staging: Some(staging),
                        uploads: None,
                    },
                    &request,
                    NOW,
                )
                .await,
            )
            .unwrap()
        }
    }

    #[tokio::test]
    async fn a_publish_is_refused_what_it_cannot_do_and_accepted_with_its_moment() {
        let s = Scene::new().await;
        let staging = Staging::memory();
        let photo = staged(&staging, b"photo").await;
        let file = |id: &str| serde_json::json!({ "from": "staged", "stagedID": id, "mimeType": "image/png" });

        let refused = |answer: serde_json::Value, kind: &str| {
            assert_eq!(answer["error"]["kind"], kind, "{answer}");
        };
        refused(
            s.call(
                &staging,
                serde_json::json!({ "verb": "publish-post", "channelIDs": ["nope"], "body": "x" }),
            )
            .await,
            "not-found",
        );
        refused(
            s.call(
                &staging,
                serde_json::json!({ "verb": "publish-post", "channelIDs": [s.main_id()] }),
            )
            .await,
            "invalid",
        );
        refused(
            s.call(
                &staging,
                serde_json::json!({ "verb": "publish-post", "channelIDs": [s.main_id()], "files": [file(&"0".repeat(32))] }),
            )
            .await,
            "not-found",
        );
        assert!(s.pending().await.is_empty(), "nothing refused was accepted");

        let answer = s
            .call(
                &staging,
                serde_json::json!({ "verb": "publish-post", "channelIDs": [s.main_id()], "body": "hi", "files": [file(&photo)] }),
            )
            .await;
        assert_eq!(
            answer["ok"],
            serde_json::json!({ "publishedAt": NOW }),
            "{answer}"
        );
        let (_, held) = s.pending().await.remove(0);
        let Work::PublishPost {
            device,
            published_at,
            ..
        } = &held.work
        else {
            panic!("not a publish")
        };
        assert_eq!(device.as_deref(), Some(staging.device()));
        assert_eq!(published_at, NOW);
    }

    #[tokio::test]
    async fn a_publish_of_words_names_no_device() {
        let s = Scene::new().await;
        let staging = Staging::memory();
        s.call(
            &staging,
            serde_json::json!({ "verb": "publish-post", "channelIDs": [s.main_id()], "body": "hi" }),
        )
        .await;
        let Work::PublishPost { device, .. } = &s.pending().await[0].1.work else {
            panic!("not a publish")
        };
        assert_eq!(device, &None, "any instance can upload it");
    }

    #[tokio::test]
    async fn the_pending_read_says_whether_a_publish_is_uploaded_and_shows_no_item() {
        let s = Scene::new().await;
        s.publisher.state.lock().unwrap().failing_commits = 1;
        s.accept_work("p1", publish(&[s.main], "hi", vec![], None))
            .await;
        let read = || async {
            let answer: serde_json::Value = serde_json::from_str(
                &crate::api::read(&s.gestures(), r#"{"read":"pending"}"#).await,
            )
            .unwrap();
            answer["ok"][0].clone()
        };
        let before = read().await;
        assert_eq!(before["uploaded"], false, "{before}");
        assert_eq!(before["body"], "hi");
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
        let after = read().await;
        assert_eq!(after["uploaded"], true, "{after}");
        assert!(after.get("item").is_none(), "{after}");
    }

    impl Scene {
        async fn cancel(&self, id: &str) -> serde_json::Value {
            let request = serde_json::json!({
                "id": "x1",
                "command": { "verb": "cancel", "commandID": id },
            })
            .to_string();
            serde_json::from_str(&crate::api::call(&self.gestures(), &request, NOW).await).unwrap()
        }

        fn deletes(&self) -> Vec<String> {
            self.deleted()
        }
    }

    #[tokio::test]
    async fn a_publish_cancelled_before_its_upload_uploads_nothing_and_releases_its_files() {
        let s = Scene::new().await;
        let holder = Arc::new(Staging::memory());
        let photo = staged(&holder, b"photo").await;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "hi",
                vec![staged_file(&photo, "a.png")],
                Some(holder.device()),
            ),
        )
        .await;
        assert_eq!(s.cancel("p1").await["ok"], serde_json::Value::Null);
        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .finished,
            1
        );
        assert!(s.uploads().is_empty());
        assert!(holder.finished().await.unwrap().is_empty(), "released");
        assert!(s.pending().await.is_empty());
        assert!(s.published_in(&s.main).await.is_none());
    }

    #[tokio::test]
    async fn a_publish_cancelled_after_its_upload_deletes_what_it_uploaded_and_nothing_held() {
        let s = Scene::new().await;
        let holder = Arc::new(Staging::memory());
        let photo = staged(&holder, b"photo").await;
        let held = pin_manifest::AttachmentRef {
            url: "sia://library".into(),
            mime_type: "audio/mpeg".into(),
            filename: None,
            byte_size: 9,
            content_hash: None,
            object_id: Some("library".into()),
        };
        s.publisher.state.lock().unwrap().failing_commits = 1;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "hi",
                vec![staged_file(&photo, "a.png"), PostFile::Held(held)],
                Some(holder.device()),
            ),
        )
        .await;
        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .failed,
            1
        );
        assert_eq!(s.uploads().len(), 1);

        s.cancel("p1").await;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert_eq!(
            s.deletes(),
            ["up0-0", "up0-1"],
            "the picked file and the words"
        );
        assert!(s.published_in(&s.main).await.is_none());
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn a_cancel_after_the_post_reached_a_channel_keeps_it_published() {
        let s = Scene::new().await;
        s.accept_work("p1", publish(&[s.main, s.other], "both", vec![], None))
            .await;
        let other = pin_crypto::channel_id(&s.other);
        s.publisher.state.lock().unwrap().failing_channel = Some(other);
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
        assert!(s.published_in(&s.main).await.is_some());

        // Too late for main: the post stays there, nothing is deleted, and the cancel ends it.
        s.cancel("p1").await;
        s.publisher.state.lock().unwrap().failing_channel = None;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert!(s.published_in(&s.main).await.is_some());
        assert!(
            s.published_in(&s.other).await.is_none(),
            "never committed after the cancel"
        );
        assert!(s.deletes().is_empty());
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn a_cancel_arriving_during_a_pass_stops_it_before_its_next_commit() {
        let s = Scene::new().await;
        s.accept_work("p1", publish(&[s.main, s.other], "both", vec![], None))
            .await;
        s.publisher.state.lock().unwrap().cancel_after_commit = Some("p1".into());
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
        assert_eq!(
            s.commits(),
            [s.main_id()],
            "the commit after the cancel not made"
        );
        assert!(
            s.published_in(&s.main).await.is_some(),
            "the one before it stays"
        );
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn a_delete_cannot_be_cancelled_and_a_finished_command_is_left_alone() {
        let s = Scene::new().await;
        s.accept("d1").await;
        assert_eq!(s.cancel("d1").await["error"]["kind"], "invalid");
        assert!(!s.pending().await[0].1.cancelled);
        assert_eq!(s.cancel("gone").await["ok"], serde_json::Value::Null);
        assert_eq!(s.pending().await.len(), 1, "nothing written for it");
    }

    #[tokio::test]
    async fn progress_written_after_a_cancel_keeps_the_cancel() {
        let s = Scene::new().await;
        s.accept_work("p1", publish(&[s.main], "hi", vec![], None))
            .await;
        let (_, stale) = s.pending().await.remove(0);
        s.cancel("p1").await;
        write_pending(&s.ctx(), "p1", &stale).await.unwrap();
        assert!(s.pending().await[0].1.cancelled);
    }

    #[tokio::test]
    async fn staged_files_an_earlier_run_left_are_released_unless_a_command_names_them() {
        let s = Scene::new().await;
        let mut name = [0u8; 8];
        pin_crypto::fill_random(&mut name).unwrap();
        let dir = std::env::temp_dir().join(format!("pin-pending-staging-{name:02x?}"));
        let earlier = Staging::native(dir.clone()).await.unwrap();
        let named = staged(&earlier, b"named").await;
        let left = staged(&earlier, b"left behind").await;
        let device = earlier.device().to_string();
        drop(earlier);
        s.publisher.state.lock().unwrap().failing_uploads = 1;
        s.accept_work(
            "p1",
            publish(
                &[s.main],
                "hi",
                vec![staged_file(&named, "n.png")],
                Some(&device),
            ),
        )
        .await;

        let now = Arc::new(Staging::native(dir.clone()).await.unwrap());
        pass_with(&s.ctx_with(&now), &mut HashMap::new(), 0).await;
        assert_eq!(now.finished().await.unwrap(), vec![named]);
        assert!(!now.finished().await.unwrap().contains(&left));
        let _ = std::fs::remove_dir_all(dir);
    }

    mod uploads {
        use super::*;
        use crate::uploads::{UploadFile, UploadRequest, Uploads};
        use std::sync::atomic::{AtomicUsize, Ordering};

        fn request(id: &str, staged: &[&str]) -> UploadRequest {
            UploadRequest {
                upload_id: id.into(),
                files: staged
                    .iter()
                    .enumerate()
                    .map(|(i, staged_id)| UploadFile {
                        staged_id: (*staged_id).into(),
                        mime_type: "image/png".into(),
                        filename: Some(format!("f{i}.png")),
                    })
                    .collect(),
            }
        }

        fn library() -> pin_manifest::AttachmentRef {
            pin_manifest::AttachmentRef {
                url: "sia://library".into(),
                mime_type: "audio/mpeg".into(),
                filename: None,
                byte_size: 9,
                content_hash: Some("hash".into()),
                object_id: Some("library".into()),
            }
        }

        impl Scene {
            async fn call_on(
                &self,
                uploads: &Uploads,
                command: serde_json::Value,
            ) -> serde_json::Value {
                let request = serde_json::json!({ "id": "p1", "command": command }).to_string();
                serde_json::from_str(
                    &crate::api::call_here(
                        &self.gestures(),
                        crate::api::Here {
                            staging: None,
                            uploads: Some(uploads),
                        },
                        &request,
                        NOW,
                    )
                    .await,
                )
                .unwrap()
            }
        }

        #[tokio::test]
        async fn an_upload_answers_its_files_in_order_reports_progress_and_releases_them() {
            let s = Scene::new().await;
            let holder = Staging::memory();
            let a = staged(&holder, b"first").await;
            let b = staged(&holder, b"second one").await;
            let uploads = Uploads::new();
            let shards = Arc::new(AtomicUsize::new(0));
            let counted = shards.clone();
            let made = uploads
                .upload(
                    &s.publisher,
                    &holder,
                    request("u1", &[&a, &b]),
                    Some(Arc::new(move || {
                        counted.fetch_add(1, Ordering::SeqCst);
                    })),
                )
                .await
                .unwrap();
            assert_eq!(
                s.uploads(),
                vec![vec![b"first".to_vec(), b"second one".to_vec()]]
            );
            assert_eq!(
                made.iter()
                    .map(|m| m.object_id.clone().unwrap())
                    .collect::<Vec<_>>(),
                ["up0-0", "up0-1"]
            );
            assert_eq!(made[1].byte_size, 10);
            assert_eq!(made[1].filename.as_deref(), Some("f1.png"));
            assert_eq!(
                made[1].content_hash,
                Some(pin_crypto::content_hash(b"second one"))
            );
            assert_eq!(shards.load(Ordering::SeqCst), 2);
            assert!(holder.finished().await.unwrap().is_empty(), "released");
            assert_eq!(uploads.finished("u1"), Some(made));
        }

        #[tokio::test]
        async fn a_failed_upload_keeps_nothing_releases_its_files_and_can_be_tried_again() {
            let s = Scene::new().await;
            let holder = Staging::memory();
            let a = staged(&holder, b"first").await;
            let uploads = Uploads::new();
            s.publisher.state.lock().unwrap().failing_uploads = 1;
            assert!(uploads
                .upload(&s.publisher, &holder, request("u1", &[&a]), None)
                .await
                .is_err());
            assert!(uploads.finished("u1").is_none());
            assert!(holder.finished().await.unwrap().is_empty(), "released");

            let again = staged(&holder, b"first").await;
            assert!(uploads
                .upload(&s.publisher, &holder, request("u1", &[&again]), None)
                .await
                .is_ok());
        }

        #[tokio::test]
        async fn an_abandoned_upload_is_deleted_whether_it_had_finished_or_not() {
            let s = Scene::new().await;
            let holder = Staging::memory();
            let uploads = Arc::new(Uploads::new());

            let a = staged(&holder, b"done").await;
            uploads
                .upload(&s.publisher, &holder, request("u1", &[&a]), None)
                .await
                .unwrap();
            uploads.abandon(&s.publisher, "u1").await;
            assert_eq!(s.deleted(), ["up0-0"]);
            assert!(uploads.finished("u1").is_none());

            // Given up while its shards are still going: it deletes what it made on landing.
            let b = staged(&holder, b"going").await;
            let marking = uploads.clone();
            let answer = uploads
                .upload(
                    &s.publisher,
                    &holder,
                    request("u2", &[&b]),
                    Some(Arc::new(move || {
                        assert!(marking.give_up("u2").is_none());
                    })),
                )
                .await;
            assert!(answer.is_err());
            assert_eq!(s.deleted(), ["up0-0", "up1-0"]);
            assert!(uploads.finished("u2").is_none());

            uploads.abandon(&s.publisher, "never").await;
            assert_eq!(s.deleted().len(), 2);
        }

        #[tokio::test]
        async fn a_post_naming_an_upload_carries_its_files_and_takes_the_upload_over() {
            let s = Scene::new().await;
            let holder = Staging::memory();
            let a = staged(&holder, b"photo").await;
            let uploads = Uploads::new();
            let made = uploads
                .upload(&s.publisher, &holder, request("u1", &[&a]), None)
                .await
                .unwrap();

            let answer = s
                .call_on(
                    &uploads,
                    serde_json::json!({
                        "verb": "publish-post",
                        "channelIDs": [s.main_id()],
                        "body": "look",
                        "files": [
                            serde_json::json!({ "from": "held", "url": "sia://library", "mimeType": "audio/mpeg", "byteSize": 9, "contentHash": "hash", "objectID": "library" }),
                            { "from": "uploaded", "uploadID": "u1", "index": 0 },
                        ],
                    }),
                )
                .await;
            assert_eq!(answer["ok"]["publishedAt"], NOW);
            let (_, pending) = s.pending().await.remove(0);
            let Work::PublishPost { files, device, .. } = &pending.work else {
                panic!("a publish");
            };
            assert_eq!(
                files,
                &[
                    PostFile::Held(library()),
                    PostFile::Uploaded(made[0].clone())
                ]
            );
            assert_eq!(device, &None, "nothing staged: any instance finishes it");
            assert!(
                uploads.finished("u1").is_none(),
                "the record names them now"
            );
            uploads.abandon(&s.publisher, "u1").await;
            assert!(s.deleted().is_empty());

            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.uploads().len(), 2, "only the words go up again");
            assert_eq!(s.uploads()[1], vec![b"look".to_vec()]);
            let item = s.manifest_of(&s.main).await.items.remove(0);
            assert_eq!(item.attachments, Some(vec![library(), made[0].clone()]));
        }

        #[tokio::test]
        async fn a_post_naming_an_upload_not_finished_here_is_refused_and_the_upload_kept() {
            let s = Scene::new().await;
            let holder = Staging::memory();
            let a = staged(&holder, b"photo").await;
            let uploads = Uploads::new();
            uploads
                .upload(&s.publisher, &holder, request("u1", &[&a]), None)
                .await
                .unwrap();
            let post = |file: serde_json::Value| {
                serde_json::json!({
                    "verb": "publish-post",
                    "channelIDs": [s.main_id()],
                    "files": [file],
                })
            };
            let missing = s
                .call_on(
                    &uploads,
                    post(serde_json::json!({ "from": "uploaded", "uploadID": "u9", "index": 0 })),
                )
                .await;
            assert_eq!(missing["error"]["kind"], "not-found");
            let past = s
                .call_on(
                    &uploads,
                    post(serde_json::json!({ "from": "uploaded", "uploadID": "u1", "index": 1 })),
                )
                .await;
            assert_eq!(past["error"]["kind"], "invalid");
            assert!(s.pending().await.is_empty());
            assert!(
                uploads.finished("u1").is_some(),
                "still the client's to name or abandon"
            );
        }

        #[tokio::test]
        async fn a_cancel_gives_back_uploaded_files_and_never_a_held_one() {
            let uploaded = |id: &str| pin_manifest::AttachmentRef {
                object_id: Some(id.into()),
                url: format!("sia://{id}"),
                ..library()
            };
            // Before the words went up.
            let s = Scene::new().await;
            s.accept_work(
                "p1",
                publish(
                    &[s.main],
                    "hi",
                    vec![
                        PostFile::Uploaded(uploaded("picked")),
                        PostFile::Held(library()),
                    ],
                    None,
                ),
            )
            .await;
            s.cancel("p1").await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted(), ["picked"]);
            assert!(s.uploads().is_empty());

            // After: the words too.
            let s = Scene::new().await;
            s.publisher.state.lock().unwrap().failing_commits = 1;
            s.accept_work(
                "p1",
                publish(
                    &[s.main],
                    "hi",
                    vec![
                        PostFile::Uploaded(uploaded("picked")),
                        PostFile::Held(library()),
                    ],
                    None,
                ),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            s.cancel("p1").await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted(), ["picked", "up0-0"]);
            assert!(s.published_in(&s.main).await.is_none());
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
