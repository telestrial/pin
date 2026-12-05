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
//!
//! How far an upload has got is `UploadProgress`: memory only, on the device uploading,
//! because a shard count written to the doc would move the snapshot every few seconds for
//! nothing anyone has to keep.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};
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
    /// Take one file out of one of this identity's posts. The post keeps its words, its other
    /// files and its place; nothing is uploaded.
    RemoveFile {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        /// The file, by the share URL the post names it with.
        url: String,
        /// What taking the file out frees, recorded before the commit that takes it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Removed>,
    },
    /// Say something on a post, or reply to something said on one: the words and any files
    /// go up first, then the signed record is written, the way a post's bytes go up before
    /// its channel names them.
    Comment {
        /// What it is said on.
        on: CommentOn,
        /// The version it answers: the content hash of what was on screen, as a gesture's.
        version: String,
        /// The words, as typed. May be empty when there are files.
        body: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        facets: Vec<pin_engagement::Facet>,
        /// Its files, in the order they show: staged on a device, or held (a library item,
        /// which it only names).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<PostFile>,
        /// When it was said, minted when the command was accepted. With this identity it is
        /// the comment's address, so a retry writes the same record rather than a second one.
        #[serde(rename = "createdAt")]
        created_at: String,
        /// The store holding the picked files, while any are to upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// What the upload made, recorded before the record names any of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upload: Option<CommentUpload>,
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
    /// Replace one of this identity's posts with a new version: new words, files kept,
    /// dropped or added. The post keeps its identity — its channel and the moment it was
    /// published — so it keeps its place and everything said about it.
    EditPost {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        /// The words, as typed. May be empty when there are files.
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facets: Option<Vec<pin_manifest::Facet>>,
        /// The new version's files, in the order they show: a file the post already had is
        /// held, one picked for the edit is staged.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<PostFile>,
        /// As for a publish: the store holding the picked files while any are to upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// The new version as uploaded, recorded before the channel is committed to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<pin_manifest::ItemRef>,
        /// What replacing the old version frees, recorded BEFORE the commit that replaces it
        /// — once it is replaced, the manifest no longer says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Removed>,
    },
    /// Take one of this identity's channels down: marked deleted, its posts' endorsements
    /// withdrawn, reposts of them out of this identity's other channels, its records cleared
    /// and the bytes nothing else references freed. Its settings entries go when the command
    /// is accepted, so it is off every screen and unadvertised from the press.
    DeleteChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
        /// The channel's key, sealed under the published-state key (`seal_channel_key`): its
        /// settings entry is gone once the command is accepted, and every step still needs it.
        #[serde(rename = "channelKey")]
        channel_key: String,
        /// What taking the channel down frees, recorded before anything is taken down.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<RemovedChannel>,
    },
    /// Circulate a post, or a comment under one, in one of this identity's channels: a
    /// portal in its manifest, no bytes. This identity's repost endorsement stands while any
    /// of its channels carries the portal.
    Repost {
        #[serde(rename = "channelID")]
        channel_id: String,
        target: pin_manifest::PortalAddress,
        /// When it was circulated, minted when the command was accepted: what it sorts by
        /// in this channel.
        #[serde(rename = "repostedAt")]
        reposted_at: String,
        /// The source channel's name, cached on the portal so a row renders before it
        /// resolves.
        #[serde(
            rename = "cachedName",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        cached_name: Option<String>,
        /// The version circulated, for the endorsement: the post's content hash as seen.
        #[serde(
            rename = "contentHash",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        content_hash: Option<String>,
    },
    /// Stop circulating it in one of this identity's channels. The repost endorsement is
    /// withdrawn once none of them carries it.
    Unrepost {
        #[serde(rename = "channelID")]
        channel_id: String,
        target: pin_manifest::PortalAddress,
    },
    /// Set or clear the profile's avatar and cover. A picked image goes up from the device
    /// that staged it, then the profile names it, then what it replaced is freed. A field
    /// left out is not touched.
    SetProfileImages {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avatar: Option<ImageChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cover: Option<ImageChange>,
        /// When it was accepted, which orders it against another save of the same image: the
        /// profile records the moment of the save that set each one (`ProfileRecord`), and an
        /// older save finding a newer one there leaves that image alone.
        #[serde(rename = "savedAt")]
        saved_at: String,
        /// The store holding the picked images, while any are to upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// What the upload made, recorded before the profile names any of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upload: Option<ProfileUpload>,
        /// The objects the save frees: the images it replaces or clears, recorded BEFORE the
        /// profile stops naming them — once it does, nothing says what they were.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Vec<String>>,
    },
    /// Create a channel. Its key is not held here: it is derived again from the app key and
    /// this record's command id (`pin_derive::created_channel_key`).
    #[serde(rename_all = "camelCase")]
    CreateChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
        name: String,
        description: String,
        visibility: String,
        show_on_profile: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avatar: Option<ImagePick>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cover: Option<ImagePick>,
        /// When it was accepted: the manifest's first `publishedAt`, and the moment the
        /// channel is recorded as created, so a step run again writes the same.
        created_at: String,
        /// The store holding the picked images, while any are to upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// What the upload made, recorded before the manifest names any of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upload: Option<ChannelUpload>,
        /// The manifest is committed: from here a cancel is refused, and the channel is
        /// taken down by deleting it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        committed: bool,
    },
    /// Change one of this identity's channels: its name, description, whether it takes
    /// comments, its images. A field left out is not touched.
    #[serde(rename_all = "camelCase")]
    EditChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comments: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avatar: Option<ChannelImageChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cover: Option<ChannelImageChange>,
        /// The store holding the picked images, while any are to upload.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// What the upload made, recorded before the manifest names any of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upload: Option<ChannelUpload>,
        /// The images the edit replaces or clears, as object ids, recorded BEFORE the
        /// manifest stops naming them — once it does, nothing says what they were.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Vec<String>>,
        /// The edited manifest is committed: from here a cancel is refused.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        committed: bool,
    },
    /// Block a person: work out what the block takes from this identity's relations with
    /// them, write the block record, then take each of those away.
    #[serde(rename_all = "camelCase")]
    Block {
        did: String,
        /// This identity's members-only channels to remove them from.
        remove_from: Vec<String>,
        /// Their members-only channels this identity leaves.
        leave: Vec<String>,
        /// What the block takes, worked out and recorded before the block record is written,
        /// so a step run again takes the same.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<crate::moderation::Undo>,
        /// The steps done, by name.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        done: Vec<String>,
    },
    /// Lift a block, and put back what it took.
    #[serde(rename_all = "camelCase")]
    Unblock {
        did: String,
        /// What the block took, copied out of the block record before it is deleted — once
        /// it is, nothing else says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<crate::moderation::Undo>,
        /// The steps done, by name.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        done: Vec<String>,
    },
    /// Keep something: mirror its bytes into this identity's scope and record the pin.
    Pin {
        target: crate::pins::PinTarget,
        /// When it was pinned, minted when the command was accepted. A library pin's
        /// address, so a retry writes the same record.
        #[serde(rename = "pinnedAt")]
        pinned_at: String,
        /// The record to write, once what the target names has been found and its bytes
        /// pinned: what a cancel gives back while no record names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pin: Option<crate::pins::PinnedRecord>,
        /// What the pin of an earlier version held and this one does not, recorded before
        /// the record that names it is replaced.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Vec<String>>,
    },
    /// Stop keeping something: its record goes, and the bytes nothing else holds are freed.
    Unpin {
        target: crate::pins::PinTarget,
        /// What the pin held, recorded before its record is deleted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removed: Option<Vec<String>>,
    },
    /// Keep every post of a channel as it reads now: a `pin` of each not already kept.
    PinChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Stop keeping every post of a channel: an `unpin` of each kept or being pinned.
    UnpinChannel {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    /// Keep a file the person picked in their library: uploaded, then recorded as a pin.
    SaveToLibrary {
        /// The picked file, staged on `device`.
        file: PostFile,
        /// When it was saved, minted when the command was accepted: its address in the
        /// library, so a retry writes the same record.
        #[serde(rename = "savedAt")]
        saved_at: String,
        /// The store holding the picked file, until it is uploaded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// The pin the upload makes, recorded before it is written: what a cancel gives back
        /// while no record names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pin: Option<crate::pins::PinnedRecord>,
    },
}

/// A picked image for a new channel: the staged file and its type.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ImagePick {
    #[serde(rename = "stagedID")]
    pub staged_id: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// What a channel edit does to one of its images: set it to a picked one, or clear it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ChannelImageChange {
    Set(ImagePick),
    Remove,
}

impl ChannelImageChange {
    fn pick(&self) -> Option<&ImagePick> {
        match self {
            ChannelImageChange::Set(pick) => Some(pick),
            ChannelImageChange::Remove => None,
        }
    }
}

/// What a new channel's upload made: its images, as its manifest will name them, and the
/// objects holding them, which a cancel gives back.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ChannelUpload {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<pin_manifest::ChannelImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<pin_manifest::ChannelImage>,
}

/// What a profile image save does to one image: set it to a staged picture, or clear it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ImageChange {
    /// The staged id of the picked image.
    Set(String),
    Remove,
}

/// What a profile image save's upload made: each image's object as `(id, url)`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ProfileUpload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<(String, String)>,
}

/// What a deleted channel leaves to clean up, recorded while its manifest still says.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RemovedChannel {
    /// Sia objects nothing else of this identity's referenced when they were recorded: its
    /// posts' bodies and files, its images, and every object its publish states name.
    /// Re-checked against the references as they stand when they are deleted.
    #[serde(rename = "objectIDs")]
    pub object_ids: Vec<String>,
    /// Each post, by when it was published, with its files' content hashes: the subjects of
    /// this identity's endorsements on it.
    pub posts: Vec<RemovedPost>,
    /// The publish-state records to clear.
    pub published: Vec<String>,
}

/// One of a deleted channel's posts, as its endorsements are addressed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemovedPost {
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}

/// A channel key as a delete-channel record holds it. The record sits in the doc unsealed,
/// so the key is sealed in it as every other record holding a key is.
pub fn seal_channel_key(app_key: &[u8; 32], channel_key: &[u8; 32]) -> Result<String, String> {
    pin_crypto::encrypt(&pin_derive::published_key(app_key), channel_key)
}

fn open_channel_key(app_key: &[u8; 32], sealed: &str) -> Result<[u8; 32], String> {
    pin_crypto::decrypt(&pin_derive::published_key(app_key), sealed)?
        .try_into()
        .map_err(|_| "a sealed channel key is not 32 bytes".to_string())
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
    Held(pin_manifest::AttachmentRef),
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

/// What a comment is said on: a post, or a comment under one, which a reply answers. The post
/// is named either way, since a reply too names the post it sits under.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CommentOn {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<CommentAddress>,
}

/// A comment's intrinsic address.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CommentAddress {
    pub actor: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl CommentOn {
    /// What a gesture or a comment on it names.
    pub fn target(&self) -> crate::gesture::Endorsed {
        match &self.comment {
            Some(c) => crate::gesture::Endorsed::Comment {
                actor: c.actor.clone(),
                created_at: c.created_at.clone(),
            },
            None => crate::gesture::Endorsed::Post {
                channel_id: self.channel_id.clone(),
                published_at: self.published_at.clone(),
                attachment: None,
            },
        }
    }
}

/// What a comment's upload made.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommentUpload {
    /// The words' own object, `(id, url)`: what makes the comment pinnable. None for a
    /// comment of files only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_object: Option<(String, String)>,
    /// Its files as the record names them, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<pin_engagement::CommentAttachment>,
    /// The objects the upload made for its files, to give back if it is withdrawn. Never a
    /// held file, which has its own reason to exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub minted: Vec<String>,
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

    /// The channel and portal a repost or unrepost is about. A newer one for the same pair
    /// replaces it when accepted, so the last press is what lands whatever order the loop
    /// takes them in.
    pub fn portal(&self) -> Option<(&str, &pin_manifest::PortalAddress)> {
        match self {
            Work::Repost {
                channel_id, target, ..
            }
            | Work::Unrepost { channel_id, target } => Some((channel_id, target)),
            _ => None,
        }
    }

    /// What a pin or unpin is of. A later one of the same thing waits for it.
    pub fn pin_target(&self) -> Option<&crate::pins::PinTarget> {
        match self {
            Work::Pin { target, .. } | Work::Unpin { target, .. } => Some(target),
            _ => None,
        }
    }

    /// The channel a channel pin or unpin is of. A later one of the same channel waits for it.
    pub fn channel_press(&self) -> Option<&str> {
        match self {
            Work::PinChannel { channel_id } | Work::UnpinChannel { channel_id } => Some(channel_id),
            _ => None,
        }
    }

    /// The staged files this work names, while its upload is still to do.
    pub fn staged(&self) -> Vec<&str> {
        match self {
            Work::PublishPost {
                files, item: None, ..
            }
            | Work::EditPost {
                files, item: None, ..
            }
            | Work::Comment {
                files,
                upload: None,
                ..
            } => files
                .iter()
                .filter_map(|f| match f {
                    PostFile::Staged { staged_id, .. } => Some(staged_id.as_str()),
                    PostFile::Held(_) => None,
                })
                .collect(),
            Work::SaveToLibrary {
                file: PostFile::Staged { staged_id, .. },
                pin: None,
                ..
            } => vec![staged_id.as_str()],
            Work::SetProfileImages {
                avatar,
                cover,
                upload: None,
                ..
            } => [avatar, cover]
                .into_iter()
                .filter_map(|c| match c {
                    Some(ImageChange::Set(staged_id)) => Some(staged_id.as_str()),
                    _ => None,
                })
                .collect(),
            Work::CreateChannel {
                avatar,
                cover,
                upload: None,
                ..
            } => [avatar, cover]
                .into_iter()
                .flatten()
                .map(|p| p.staged_id.as_str())
                .collect(),
            Work::EditChannel {
                avatar,
                cover,
                upload: None,
                ..
            } => [avatar, cover]
                .into_iter()
                .flatten()
                .filter_map(ChannelImageChange::pick)
                .map(|p| p.staged_id.as_str())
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
    /// Point an owned channel's manifest locator at the deleted marker, and keep it for this
    /// identity's instances to answer with, as `own_manifest::mark_own_deleted` does.
    fn mark_deleted(&self, channel_key: &[u8; 32]) -> impl Future<Output = Result<(), String>>;
    /// Mirror the object a share URL names into this identity's scope. Answers its id.
    fn pin_object(&self, url: &str) -> impl Future<Output = Result<String, String>>;
    /// Read a channel now, as a page visit does but counting no view
    /// (`sightings::read_channel_now`).
    fn read_channel(
        &self,
        channel_key: &[u8; 32],
        author: &str,
        now: &str,
    ) -> impl Future<Output = crate::ChannelVisit>;
}

/// Sia itself, and the network a channel is read through.
pub struct SiaPublisher<N: crate::net::Network> {
    pub own: crate::OwnManifestContext,
    pub reader: crate::DiscoverContext<N>,
}

impl<N: crate::net::Network> Publisher for SiaPublisher<N> {
    async fn upload(
        &self,
        readers: Vec<StagedReader>,
        on_shard: Option<pin_sia::ShardCallback>,
    ) -> Result<Vec<pin_sia::Uploaded>, String> {
        self.own.sia.upload_readers_packed(readers, on_shard).await
    }

    async fn commit(&self, channel_key: &[u8; 32], manifest_json: &str) -> Result<(), String> {
        crate::own_manifest::commit_own_manifest(&self.own, channel_key, manifest_json)
            .await
            .map(|_| ())
    }

    async fn delete_objects(&self, ids: Vec<String>) -> Vec<String> {
        if ids.is_empty() {
            return Vec::new();
        }
        crate::reclaim(&self.own.sia, ids, "pending")
            .await
            .failed
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    async fn mark_deleted(&self, channel_key: &[u8; 32]) -> Result<(), String> {
        crate::own_manifest::mark_own_deleted(&self.own.doc, self.own.author_id, channel_key).await
    }

    async fn pin_object(&self, url: &str) -> Result<String, String> {
        self.own.sia.pin_from_share_url(url).await
    }

    async fn read_channel(
        &self,
        channel_key: &[u8; 32],
        author: &str,
        now: &str,
    ) -> crate::ChannelVisit {
        let own_did = crate::own_did(&self.own.app_key);
        crate::sightings::read_channel_now(&self.reader, &own_did, channel_key, author, now).await
    }
}

/// How far each upload this process is running has got, by command id: shards sent, and an
/// ESTIMATE of how many there will be (`pin_sia::packed_upload_shards`), which sent can
/// pass. Held while the upload runs and dropped when it ends, either way.
#[derive(Default)]
pub struct UploadProgress(Mutex<HashMap<String, (u64, u64)>>);

impl UploadProgress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every upload running, as JSON `{"<command id>": [sent, expected]}`.
    pub fn json(&self) -> String {
        serde_json::to_string(&*self.0.lock().unwrap()).expect("progress serializes")
    }

    fn start(&self, id: &str, expected: u64) {
        self.0.lock().unwrap().insert(id.into(), (0, expected));
    }

    fn sent(&self, id: &str) {
        if let Some((sent, _)) = self.0.lock().unwrap().get_mut(id) {
            *sent += 1;
        }
    }

    fn end(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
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
    /// How far this device's uploads have got, for a client to show.
    pub progress: Arc<UploadProgress>,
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
            Work::RemoveFile { .. } => remove_file(ctx, id, pending, now).await?,
            Work::Comment { .. } => comment(ctx, id, pending).await?,
            Work::PublishPost { .. } => publish_post(ctx, id, pending, now).await?,
            Work::EditPost { .. } => edit_post(ctx, id, pending, now).await?,
            Work::DeleteChannel { .. } => delete_channel(ctx, id, pending, now).await?,
            Work::Repost { .. } | Work::Unrepost { .. } => set_repost(ctx, &pending, now).await?,
            Work::SetProfileImages { .. } => set_profile_images(ctx, id, pending, now).await?,
            Work::CreateChannel { .. } => create_channel(ctx, id, pending).await?,
            Work::EditChannel { .. } => edit_channel(ctx, id, pending, now).await?,
            Work::Block { .. } => block(ctx, id, pending, now).await?,
            Work::Unblock { .. } => unblock(ctx, id, pending, now).await?,
            Work::Pin { .. } => pin(ctx, id, pending, now).await?,
            Work::Unpin { .. } => unpin(ctx, id, pending).await?,
            Work::PinChannel { .. } => pin_channel(ctx, id, &pending, now).await?,
            Work::UnpinChannel { .. } => unpin_channel(ctx, id, &pending, now).await?,
            Work::SaveToLibrary { .. } => save_to_library(ctx, id, pending).await?,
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
    let pins = crate::pins::read_pins(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    if pins.unreadable > 0 {
        return Err(format!("{} pin(s) will not read", pins.unreadable));
    }
    for (_, pin) in pins.pins {
        set.extend(pin.object_ids());
    }
    Ok(set)
}

/// The steps of a delete, in order. Each can run again after a crash:
///
/// 1. RECORD what the post frees — its body and attachments nothing else references — while
///    the manifest still names them. A post already gone records nothing.
/// 2. COMMIT its channel's manifest without it.
/// 3. WITHDRAW every like and repost of this identity's on it and its files. Delivery knocks
///    the withdrawals, the directory drops them; its own pin goes with the directory pass,
///    which no longer finds the post in the manifest.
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

    // 3. Withdraw. The post's own pin goes with the directory pass, which no longer finds it
    // in the manifest.
    if withdraw_own(ctx, &channel_id, &published_at, &removed.attachments).await? {
        ctx.asks.deliver();
        ctx.asks.engage();
    }
    ctx.asks.publish_directory();

    // 4. Reposts elsewhere.
    let address = pin_manifest::PortalAddress {
        did_dht: crate::own_did(&ctx.app_key),
        channel_id: channel_id.clone(),
        published_at: published_at.clone(),
        comment: None,
    };
    remove_reposts(ctx, &settings, &channel_id, |a| a == &address, now).await?;

    // 5. Delete.
    if !removed.object_ids.is_empty() {
        let failed = free(ctx, &settings, &removed.object_ids).await?;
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

/// The steps of taking one file out of a post, in order. Each can run again after a crash:
///
/// 1. RECORD what the file frees — its object, unless something else of this identity's
///    references it — and its content hash, while the manifest still names it. A file
///    already gone, or a post or channel gone, records nothing.
/// 2. COMMIT its channel's manifest with the post minus the file. The post keeps its words,
///    its other files and its place; `editedAt` says it changed.
/// 3. WITHDRAW this identity's endorsements on the file.
/// 4. DELETE what step 1 recorded, less anything referenced now. What fails stays recorded.
async fn remove_file<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::RemoveFile {
        channel_id,
        published_at,
        url,
        removed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let k = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .map(|o| {
            pin_crypto::channel_key_from_base64(&o.record.channel_key)
                .ok_or_else(|| format!("{channel_id}: not a channel key"))
        })
        .transpose()?;
    let manifest = match &k {
        Some(k) => Some(
            own_manifest(ctx, &channel_id, k)
                .await
                .ok_or_else(|| format!("{channel_id}: manifest will not open"))?,
        ),
        None => None,
    };
    // The post, while it still names the file.
    let post = manifest.as_ref().and_then(|m| {
        m.items
            .iter()
            .find(|i| i.published_at == published_at)
            .filter(|i| i.attachments.iter().flatten().any(|a| a.url == url))
            .cloned()
    });

    // 1. Record.
    let removed = match removed {
        Some(r) => r,
        None => {
            let r = match (&manifest, &post) {
                (Some(m), Some(post)) => {
                    let protected = referenced(ctx, &settings, Some(&channel_id)).await?;
                    let out = pin_manifest::remove_attachment(m, &post.id, &url, &protected, now)?;
                    Removed {
                        object_ids: out.orphaned_object_ids,
                        attachments: post
                            .attachments
                            .iter()
                            .flatten()
                            .filter(|a| a.url == url)
                            .filter_map(|a| a.content_hash.clone())
                            .collect(),
                    }
                }
                _ => Removed::default(),
            };
            if let Work::RemoveFile { removed: slot, .. } = &mut pending.work {
                *slot = Some(r.clone());
            }
            write_pending(ctx, id, &pending).await?;
            r
        }
    };

    // 2. Commit.
    if let (Some(k), Some(m), Some(post)) = (&k, &manifest, &post) {
        let next = pin_manifest::remove_attachment(m, &post.id, &url, &HashSet::new(), now)?;
        let json =
            serde_json::to_string(&next.manifest).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(k, &json).await?;
    }

    // 3. Withdraw.
    let subjects: Vec<String> = removed
        .attachments
        .iter()
        .map(|hash| pin_crypto::attachment_subject(&channel_id, &published_at, hash))
        .collect();
    if withdraw_subjects(ctx, &subjects).await? {
        ctx.asks.deliver();
        ctx.asks.engage();
    }
    ctx.asks.publish_directory();

    // 4. Delete.
    if !removed.object_ids.is_empty() {
        let failed = free(ctx, &settings, &removed.object_ids).await?;
        if !failed.is_empty() {
            if let Work::RemoveFile { removed: slot, .. } = &mut pending.work {
                *slot = Some(Removed {
                    object_ids: failed.clone(),
                    attachments: removed.attachments,
                });
            }
            write_pending(ctx, id, &pending).await?;
            return Err(format!("{} object(s) not deleted yet", failed.len()));
        }
    }
    Ok(())
}

/// Withdraw this identity's likes and reposts of a post and its files. Answers whether any
/// was held. Its `pin` endorsements are the pin reconciler's, which drops them once the post
/// is out of its channel.
async fn withdraw_own<P: Publisher>(
    ctx: &PendingContext<P>,
    channel_id: &str,
    published_at: &str,
    attachments: &[String],
) -> Result<bool, String> {
    let mut subjects = vec![pin_crypto::engagement_subject(channel_id, published_at)];
    subjects.extend(
        attachments
            .iter()
            .map(|hash| pin_crypto::attachment_subject(channel_id, published_at, hash)),
    );
    withdraw_subjects(ctx, &subjects).await
}

/// Withdraw this identity's likes and reposts of these subjects. Answers whether any was
/// held. Never a `pin`: those are `pins::reconcile_endorsements`'s alone.
async fn withdraw_subjects<P: Publisher>(
    ctx: &PendingContext<P>,
    subjects: &[String],
) -> Result<bool, String> {
    let mut withdrew = false;
    for subject in subjects {
        for kind in [pin_engagement::KIND_LIKE, pin_engagement::KIND_REPOST] {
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
    Ok(withdrew)
}

/// Take every repost `matches` out of this identity's channels other than `except`, one
/// commit per channel holding any.
async fn remove_reposts<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    except: &str,
    matches: impl Fn(&pin_manifest::PortalAddress) -> bool,
    now: &str,
) -> Result<(), String> {
    for other in &settings.own_channels {
        if other.channel_id == except {
            continue;
        }
        let Some(ok) = pin_crypto::channel_key_from_base64(&other.record.channel_key) else {
            continue;
        };
        let Some(m) = own_manifest(ctx, &other.channel_id, &ok).await else {
            continue;
        };
        let gone: Vec<pin_manifest::PortalAddress> = m
            .reposts
            .iter()
            .flatten()
            .map(|r| r.address())
            .filter(|a| matches(a))
            .collect();
        if gone.is_empty() {
            continue;
        }
        let next = gone
            .iter()
            .fold(m, |m, a| pin_manifest::remove_repost(&m, a, now));
        let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(&ok, &json).await?;
    }
    Ok(())
}

/// Put a portal in one of this identity's channels or take it out, then make this identity's
/// repost endorsement say whether any of its channels carries it:
///
/// 1. COMMIT the channel with the portal in or out, unless it already is. A channel no longer
///    this identity's has nothing to commit.
/// 2. ENDORSE when this is a repost, against the version circulated, or WITHDRAW when no
///    channel carries it any more. Taking it out of one channel of several leaves the
///    endorsement as it is.
///
/// The endorsement names the portal's author as its reference on a post: a portal is only
/// ever made of a public post, which is what a reference is for. A comment's names nothing.
async fn set_repost<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
    now: &str,
) -> Result<(), String> {
    let (channel_id, target) = pending
        .work
        .portal()
        .expect("finish dispatches on the verb");
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;

    // 1. Commit.
    if let Some(owned) = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
    {
        let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
            .ok_or_else(|| format!("{channel_id}: not a channel key"))?;
        let manifest = own_manifest(ctx, channel_id, &k)
            .await
            .ok_or_else(|| format!("{channel_id}: manifest will not open"))?;
        let next = match &pending.work {
            Work::Repost {
                reposted_at,
                cached_name,
                ..
            } if !carries(&manifest, target) => Some(pin_manifest::add_repost(
                &manifest,
                pin_manifest::RepostRef {
                    did_dht: target.did_dht.clone(),
                    channel_id: target.channel_id.clone(),
                    published_at: target.published_at.clone(),
                    reposted_at: reposted_at.clone(),
                    cached_name: cached_name.clone(),
                    comment: target.comment.clone(),
                },
                now,
            )),
            Work::Unrepost { .. } if carries(&manifest, target) => {
                Some(pin_manifest::remove_repost(&manifest, target, now))
            }
            _ => None,
        };
        if let Some(next) = next {
            let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
            ctx.publisher.commit(&k, &json).await?;
        }
    }

    // 2. Endorse or withdraw.
    let endorsed = match &target.comment {
        Some(c) => crate::gesture::Endorsed::Comment {
            actor: c.actor.clone(),
            created_at: c.created_at.clone(),
        },
        None => crate::gesture::Endorsed::Post {
            channel_id: target.channel_id.clone(),
            published_at: target.published_at.clone(),
            attachment: None,
        },
    };
    if let Work::Repost { content_hash, .. } = &pending.work {
        crate::gesture::endorse(
            &ctx.gestures(),
            pin_engagement::KIND_REPOST,
            &endorsed,
            content_hash.as_deref().unwrap_or_default(),
            Some(target.did_dht.as_str()),
            now,
        )
        .await?;
    } else if !carried_anywhere(ctx, &settings, target).await?
        && withdraw_kind(ctx, pin_engagement::KIND_REPOST, &endorsed.subject()).await?
    {
        ctx.asks.deliver();
        ctx.asks.publish_directory();
        ctx.asks.engage();
    }
    Ok(())
}

/// Whether a manifest carries a portal to this address.
fn carries(manifest: &pin_manifest::ChannelManifest, target: &pin_manifest::PortalAddress) -> bool {
    manifest
        .reposts
        .iter()
        .flatten()
        .any(|r| &r.address() == target)
}

/// Whether any of this identity's channels carries a portal to this address. A channel whose
/// manifest is held and will not open is an ERROR rather than a no: withdrawing on a channel
/// it could not read would be deny-by-absence.
async fn carried_anywhere<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    target: &pin_manifest::PortalAddress,
) -> Result<bool, String> {
    for owned in &settings.own_channels {
        let held = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &owned.channel_id,
        )
        .await?;
        // A channel with no manifest recorded has published nothing to carry it.
        if held.is_none() {
            continue;
        }
        let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
            .ok_or_else(|| format!("{}: not a channel key", owned.channel_id))?;
        let manifest = own_manifest(ctx, &owned.channel_id, &k)
            .await
            .ok_or_else(|| format!("{}: manifest will not open", owned.channel_id))?;
        if carries(&manifest, target) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Withdraw one kind of this identity's endorsement on a subject. Answers whether it was held.
async fn withdraw_kind<P: Publisher>(
    ctx: &PendingContext<P>,
    kind: &str,
    subject: &str,
) -> Result<bool, String> {
    let rkey = pin_derive::endorse_rkey(kind, subject);
    let held = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &rkey,
    )
    .await?;
    if held.is_none() {
        return Ok(false);
    }
    delete_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &rkey,
    )
    .await?;
    Ok(true)
}

/// Delete what was recorded as freed, less anything referenced now: a post or pin made since
/// that holds one of them keeps it. Answers what could not be deleted.
async fn free<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    object_ids: &[String],
) -> Result<Vec<String>, String> {
    let now_referenced = referenced(ctx, settings, None).await?;
    let free: Vec<String> = object_ids
        .iter()
        .filter(|o| !now_referenced.contains(*o))
        .cloned()
        .collect();
    Ok(ctx.publisher.delete_objects(free).await)
}

/// The object id a Sia share URL names: its path segment after `objects/`. `None` for a URL
/// not of that shape, which names nothing this can delete.
pub(crate) fn share_url_object_id(url: &str) -> Option<String> {
    let id = url.split("/objects/").nth(1)?.split('/').next()?;
    (!id.is_empty()).then(|| id.to_string())
}

/// The steps of a channel's delete, after the command took it out of settings. Each can run
/// again after a crash:
///
/// 1. RECORD what it frees while its manifest still says: its posts' bodies and files and
///    its images, less what this identity's other channels and pins reference, and every
///    object its publish states name — the manifest's, its tallies', its conversations', its
///    member tree's — with the posts whose endorsements go and the publish states to clear.
/// 2. MARK it deleted, so a reader learns it is gone rather than finding a pointer to
///    nothing. Before any byte is freed.
/// 3. WITHDRAW this identity's endorsements on its posts and their files.
/// 4. Take REPOSTS of its posts out of this identity's other channels.
/// 5. CLEAR its publish states and the doc's copy of its manifest.
/// 6. DELETE what step 1 recorded, less anything referenced now. What fails to delete stays
///    recorded for the retry.
async fn delete_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::DeleteChannel {
        channel_id,
        channel_key,
        removed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let k = open_channel_key(&ctx.app_key, &channel_key)?;
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let published_key = pin_derive::published_key(&ctx.app_key);

    // 1. Record.
    let removed = match removed {
        Some(r) => r,
        None => {
            let manifest = own_manifest(ctx, &channel_id, &k).await;
            let protected = referenced(ctx, &settings, Some(&channel_id)).await?;
            let mut object_ids = Vec::new();
            let mut posts = Vec::new();
            if let Some(m) = &manifest {
                let retracted = pin_manifest::enumerate_retract(Some(m), &protected);
                object_ids.extend(retracted.object_ids);
                object_ids.extend(
                    retracted
                        .urls
                        .iter()
                        .filter_map(|u| share_url_object_id(u))
                        .filter(|o| !protected.contains(o)),
                );
                posts = m
                    .items
                    .iter()
                    .map(|i| RemovedPost {
                        published_at: i.published_at.clone(),
                        attachments: i
                            .attachments
                            .iter()
                            .flatten()
                            .filter_map(|a| a.content_hash.clone())
                            .collect(),
                    })
                    .collect();
            }
            let mut published = vec![
                pin_derive::published_channel_rkey(&channel_id),
                pin_derive::published_engagement_rkey(&channel_id),
                pin_derive::published_conversation_rkey(&channel_id),
                pin_derive::published_members_rkey(&channel_id),
            ];
            let band_prefix = format!("members-band:{channel_id}:");
            published.extend(
                list_rkeys(&ctx.doc, ctx.author_id, pin_derive::PUBLISHED_COLLECTION)
                    .await?
                    .into_iter()
                    .filter(|r| r.starts_with(&band_prefix)),
            );
            for rkey in &published {
                if let Some(state) =
                    crate::read_published(&ctx.doc, &ctx.blobs, ctx.author_id, &published_key, rkey)
                        .await
                {
                    object_ids.push(state.id);
                    object_ids.extend(state.older_id);
                }
            }
            object_ids.sort();
            object_ids.dedup();
            let r = RemovedChannel {
                object_ids,
                posts,
                published,
            };
            pending.work = Work::DeleteChannel {
                channel_id: channel_id.clone(),
                channel_key: channel_key.clone(),
                removed: Some(r.clone()),
            };
            write_pending(ctx, id, &pending).await?;
            r
        }
    };

    // 2. Mark.
    ctx.publisher.mark_deleted(&k).await?;

    // 3. Withdraw.
    let mut withdrew = false;
    for post in &removed.posts {
        withdrew |= withdraw_own(ctx, &channel_id, &post.published_at, &post.attachments).await?;
    }
    if withdrew {
        ctx.asks.deliver();
        ctx.asks.engage();
    }
    ctx.asks.publish_directory();

    // 4. Reposts elsewhere.
    let own_did = crate::own_did(&ctx.app_key);
    remove_reposts(
        ctx,
        &settings,
        &channel_id,
        |a| a.did_dht == own_did && a.channel_id == channel_id,
        now,
    )
    .await?;

    // 5. Clear.
    for rkey in &removed.published {
        delete_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::PUBLISHED_COLLECTION,
            rkey,
        )
        .await?;
    }
    delete_record(
        &ctx.doc,
        ctx.author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        &channel_id,
    )
    .await?;

    // 6. Delete.
    if !removed.object_ids.is_empty() {
        let failed = free(ctx, &settings, &removed.object_ids).await?;
        if !failed.is_empty() {
            pending.work = Work::DeleteChannel {
                channel_id,
                channel_key,
                removed: Some(RemovedChannel {
                    object_ids: failed.clone(),
                    ..removed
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

/// Give back what a cancelled command made. A publish or an edit: the objects its upload
/// made — the words and the picked files, never a held file it named — unless the post (or
/// the edited version) reached a channel before the cancel did, in which case it stays and
/// the cancel is only dropped (taking it back down is a delete, or another edit). Its staged
/// files are released here when they are here, and otherwise by their device once nothing
/// names them (`Staging::unused`). A delete is refused a cancel when asked, so one here has
/// nothing to give back.
async fn cancel<P: Publisher>(ctx: &PendingContext<P>, pending: &Pending) -> Result<(), String> {
    if let Work::Comment { .. } = &pending.work {
        return cancel_comment(ctx, pending).await;
    }
    if let Work::SetProfileImages { .. } = &pending.work {
        return cancel_profile_images(ctx, pending).await;
    }
    if let Work::CreateChannel { .. } = &pending.work {
        return cancel_create_channel(ctx, pending).await;
    }
    if let Work::EditChannel { .. } = &pending.work {
        return cancel_edit_channel(ctx, pending).await;
    }
    if let Work::Pin { .. } = &pending.work {
        return cancel_pin(ctx, pending).await;
    }
    if let Work::SaveToLibrary { .. } = &pending.work {
        return cancel_save_to_library(ctx, pending).await;
    }
    let (channel_ids, files, device, item, reached): (Vec<String>, _, _, _, Reached) =
        match &pending.work {
            Work::PublishPost {
                channel_ids,
                files,
                published_at,
                device,
                item,
                ..
            } => (
                channel_ids.clone(),
                files,
                device,
                item,
                Reached::Post(published_at.clone()),
            ),
            Work::EditPost {
                channel_id,
                files,
                device,
                item,
                ..
            } => (
                vec![channel_id.clone()],
                files,
                device,
                item,
                Reached::Version(item.as_ref().map(|i| i.id.clone())),
            ),
            _ => return Ok(()),
        };
    release_staged(ctx, files, device.as_deref()).await?;
    let Some(item) = item else {
        return Ok(());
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
        if manifest.items.iter().any(|i| reached.is(i)) {
            log::info!(
                "curator pending: a cancelled post reached {} first; it stays",
                owned.channel_id
            );
            return Ok(());
        }
    }
    give_back(ctx, files, item).await
}

/// What tells a cancel its command's work reached a channel: a post published at that
/// moment, or the item an edit uploaded.
enum Reached {
    Post(String),
    Version(Option<String>),
}

impl Reached {
    fn is(&self, item: &pin_manifest::ItemRef) -> bool {
        match self {
            Reached::Post(published_at) => &item.published_at == published_at,
            Reached::Version(id) => id.as_deref() == Some(item.id.as_str()),
        }
    }
}

/// Delete what an upload made for a post that will not be published.
async fn give_back<P: Publisher>(
    ctx: &PendingContext<P>,
    files: &[PostFile],
    item: &pin_manifest::ItemRef,
) -> Result<(), String> {
    let failed = ctx
        .publisher
        .delete_objects(made_by_upload(files, item))
        .await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} uploaded object(s) not deleted yet",
            failed.len()
        ))
    }
}

/// The steps of a comment, in order. Each can run again after a crash:
///
/// 1. UPLOAD the words and the picked files in one packed upload — only on the device holding
///    the files, when there are any — and record what it made.
/// 2. WRITE the signed record, with its seal and reclaim marks before it
///    (`gesture::comment_writes`). Whose post it is, whether it is public and whether the
///    comment is sealed are worked out here, from what this identity knows of the channel
///    (`sightings::known_channel`): a channel it knows nothing of seals, since sealed costs a
///    reader holding no key nothing they were promised. Signed with the moment it was accepted,
///    so writing it again writes the same record.
/// 3. RELEASE the staged files.
async fn comment<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
) -> Result<(), String> {
    let Work::Comment {
        on,
        version,
        body,
        facets,
        files,
        created_at,
        device,
        upload,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };

    // 1. Upload.
    let upload = match upload {
        Some(upload) => upload,
        None => {
            let upload = upload_comment(ctx, id, &body, &files, device.as_deref()).await?;
            if let Work::Comment { upload: slot, .. } = &mut pending.work {
                *slot = Some(upload.clone());
            }
            write_pending(ctx, id, &pending).await?;
            upload
        }
    };
    if cancelled_now(ctx, id).await {
        let mut cancelled = pending.clone();
        cancelled.cancelled = true;
        return cancel_comment(ctx, &cancelled).await;
    }

    // 2. Write.
    let known = crate::sightings::known_channel(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &on.channel_id,
    )
    .await;
    let public = known
        .as_ref()
        .is_some_and(|k| k.visibility == Some(pin_manifest::ChannelVisibility::Public));
    let author = known.and_then(|k| k.author);
    let target = on.target();
    let draft = crate::gesture::CommentDraft {
        // A reply carries none whatever its channel: `comment_writes` drops it.
        reference: author.clone().filter(|_| public),
        target,
        post: (on.channel_id.clone(), on.published_at.clone()),
        version,
        post_author: author,
        body,
        attachments: upload.attachments,
        facets,
        seal_channel: (!public).then(|| on.channel_id.clone()),
        minted: upload.minted,
        body_object: upload.body_object,
    };
    crate::gesture::comment(&ctx.gestures(), &draft, &created_at).await?;

    // 3. Release.
    release_staged(ctx, &files, device.as_deref()).await
}

/// Upload a comment's words and picked files in one packed upload. Staged files are read on
/// the device holding them; elsewhere this answers `WAITING_ON_DEVICE`. Nothing to upload —
/// no words, and only held files — uploads nothing.
async fn upload_comment<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    body: &str,
    files: &[PostFile],
    device: Option<&str>,
) -> Result<CommentUpload, String> {
    let staged: Vec<&str> = files
        .iter()
        .filter_map(|f| match f {
            PostFile::Staged { staged_id, .. } => Some(staged_id.as_str()),
            PostFile::Held(_) => None,
        })
        .collect();
    let mut readers = Vec::with_capacity(staged.len() + 1);
    let mut total = 0;
    if !body.is_empty() {
        total += body.len() as u64;
        readers.push(StagedReader::from_bytes(body.as_bytes().to_vec()));
    }
    if !staged.is_empty() {
        let here = ctx.staging_of(device).ok_or(WAITING_ON_DEVICE)?;
        for staged_id in &staged {
            total += here.size(staged_id).await?.unwrap_or(0);
            readers.push(here.reader(staged_id).await?);
        }
    }
    let uploaded = if readers.is_empty() {
        Vec::new()
    } else {
        ctx.progress.start(id, pin_sia::packed_upload_shards(total));
        let progress = ctx.progress.clone();
        let shard_of = id.to_string();
        let on_shard: pin_sia::ShardCallback = Arc::new(move || progress.sent(&shard_of));
        let uploaded = ctx.publisher.upload(readers, Some(on_shard)).await;
        ctx.progress.end(id);
        uploaded?
    };
    let mut uploaded = uploaded.into_iter();
    let body_object = if body.is_empty() {
        None
    } else {
        let words = uploaded.next().ok_or("the upload answered nothing")?;
        Some((words.id, words.item_url))
    };
    let mut attachments = Vec::with_capacity(files.len());
    let mut minted = Vec::new();
    for file in files {
        attachments.push(match file {
            PostFile::Held(held) => pin_engagement::CommentAttachment {
                url: held.url.clone(),
                mime_type: held.mime_type.clone(),
                filename: held.filename.clone(),
                byte_size: held.byte_size,
                content_hash: held
                    .content_hash
                    .clone()
                    .ok_or("a held file names no content hash")?,
            },
            PostFile::Staged {
                mime_type,
                filename,
                ..
            } => {
                let u = uploaded
                    .next()
                    .ok_or("the upload answered too few objects")?;
                minted.push(u.id.clone());
                pin_engagement::CommentAttachment {
                    url: u.item_url,
                    mime_type: mime_type.clone(),
                    filename: filename.clone(),
                    byte_size: u.byte_size,
                    content_hash: u.content_hash,
                }
            }
        });
    }
    Ok(CommentUpload {
        body_object,
        attachments,
        minted,
    })
}

/// Give back what a cancelled comment's upload made, unless its record was written first —
/// then it stays, and taking it back is a withdrawal. Its staged files are released here
/// when they are here.
async fn cancel_comment<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    let Work::Comment {
        on,
        files,
        created_at,
        device,
        upload,
        ..
    } = &pending.work
    else {
        return Ok(());
    };
    release_staged(ctx, files, device.as_deref()).await?;
    let Some(upload) = upload else {
        return Ok(());
    };
    let rkey = pin_derive::comment_rkey(
        &on.target().subject(),
        &pin_crypto::comment_subject(&crate::own_did(&ctx.app_key), created_at),
    );
    let written = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::COMMENT_COLLECTION,
        &rkey,
    )
    .await?
    .is_some();
    if written {
        log::info!("curator pending: a cancelled comment was written first; it stays");
        return Ok(());
    }
    let mut made = upload.minted.clone();
    made.extend(upload.body_object.iter().map(|(id, _)| id.clone()));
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

/// The steps of a profile image save, in order. Each can run again after a crash:
///
/// 1. UPLOAD the picked images in one packed upload — on the device holding them — and
///    record what it made. An image a newer save has already set is not uploaded.
/// 2. WRITE the profile: each image this save still owns set or cleared, and stamped with
///    the moment the save was accepted. What that replaces is recorded first, as the profile
///    names it just before the write, since afterwards nothing says what it was. An image a
///    newer save set meanwhile is left alone, and its upload given back.
/// 3. FREE what was recorded, less anything this identity references now. What fails to
///    delete stays recorded for the retry.
/// 4. RELEASE the staged images.
async fn set_profile_images<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::SetProfileImages {
        avatar,
        cover,
        saved_at,
        device,
        upload,
        removed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let owns = |at: &Option<String>| at.as_deref().is_none_or(|a| a <= saved_at.as_str());
    let profile = read_profile(ctx).await?;

    // 1. Upload.
    let upload = match upload {
        Some(upload) => upload,
        None => {
            let upload = upload_images(
                ctx,
                id,
                avatar.as_ref().filter(|_| owns(&profile.avatar_at)),
                cover.as_ref().filter(|_| owns(&profile.cover_at)),
                device.as_deref(),
            )
            .await?;
            if let Work::SetProfileImages { upload: slot, .. } = &mut pending.work {
                *slot = Some(upload.clone());
            }
            write_pending(ctx, id, &pending).await?;
            upload
        }
    };
    if cancelled_now(ctx, id).await {
        let mut cancelled = pending.clone();
        cancelled.cancelled = true;
        return cancel_profile_images(ctx, &cancelled).await;
    }

    // 2. Write.
    let current = read_profile(ctx).await?;
    let mut next = current.clone();
    let mut removed = removed.unwrap_or_default();
    let mut superseded = Vec::new();
    for (change, made, url, at) in [
        (
            &avatar,
            &upload.avatar,
            &mut next.avatar_url,
            &mut next.avatar_at,
        ),
        (
            &cover,
            &upload.cover,
            &mut next.cover_url,
            &mut next.cover_at,
        ),
    ] {
        let Some(change) = change else { continue };
        if !owns(at) {
            superseded.extend(made.iter().map(|(object, _)| object.clone()));
            continue;
        }
        let image = match change {
            ImageChange::Set(_) => Some(
                made.as_ref()
                    .map(|(_, url)| url.clone())
                    .ok_or("the upload made no image")?,
            ),
            ImageChange::Remove => None,
        };
        if let Some(old) = url.as_deref().and_then(share_url_object_id) {
            if made.as_ref().map(|(object, _)| object) != Some(&old) && !removed.contains(&old) {
                removed.push(old);
            }
        }
        *url = image;
        *at = Some(saved_at.clone());
    }
    let recorded = match &pending.work {
        Work::SetProfileImages { removed, .. } => removed.clone().unwrap_or_default(),
        _ => Vec::new(),
    };
    if removed != recorded {
        if let Work::SetProfileImages { removed: slot, .. } = &mut pending.work {
            *slot = Some(removed.clone());
        }
        write_pending(ctx, id, &pending).await?;
    }
    if next != current {
        next.updated_at = now.into();
        let json = serde_json::to_vec(&next).map_err(|e| format!("encode profile: {e}"))?;
        let sealed = pin_crypto::encrypt(&pin_derive::settings_key(&ctx.app_key), &json)?;
        write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::PROFILE_COLLECTION,
            pin_derive::SELF_RKEY,
            sealed.into_bytes(),
        )
        .await?;
        ctx.asks.publish_directory();
    }
    if !superseded.is_empty() {
        let failed = ctx.publisher.delete_objects(superseded).await;
        if !failed.is_empty() {
            return Err(format!(
                "{} uploaded image(s) not deleted yet",
                failed.len()
            ));
        }
    }

    // 3. Free.
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let failed = free(ctx, &settings, &removed).await?;
    if !failed.is_empty() {
        if let Work::SetProfileImages { removed: slot, .. } = &mut pending.work {
            *slot = Some(failed.clone());
        }
        write_pending(ctx, id, &pending).await?;
        return Err(format!(
            "{} replaced image(s) not deleted yet",
            failed.len()
        ));
    }

    // 4. Release.
    release_images(ctx, &pending.work).await
}

/// This identity's profile as its settings hold it, empty when it has none.
async fn read_profile<P: Publisher>(
    ctx: &PendingContext<P>,
) -> Result<crate::settings::ProfileRecord, String> {
    Ok(
        crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await?
            .ok_or("settings not loaded yet")?
            .profile
            .unwrap_or_default(),
    )
}

/// Upload a save's picked images in one packed upload, the avatar first. Read on the device
/// holding them; elsewhere this answers `WAITING_ON_DEVICE`. Neither picked uploads nothing.
async fn upload_images<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    avatar: Option<&ImageChange>,
    cover: Option<&ImageChange>,
    device: Option<&str>,
) -> Result<ProfileUpload, String> {
    let picked = |c: Option<&ImageChange>| match c {
        Some(ImageChange::Set(staged_id)) => Some(staged_id.clone()),
        _ => None,
    };
    let (avatar, cover) = (picked(avatar), picked(cover));
    if avatar.is_none() && cover.is_none() {
        return Ok(ProfileUpload::default());
    }
    let staged: Vec<&str> = avatar
        .iter()
        .chain(cover.iter())
        .map(String::as_str)
        .collect();
    let mut uploaded = upload_staged(ctx, id, &staged, device)
        .await?
        .into_iter()
        .map(|u| (u.id, u.item_url));
    let mut next = || uploaded.next().ok_or("the upload answered too few objects");
    Ok(ProfileUpload {
        avatar: avatar.map(|_| next()).transpose()?,
        cover: cover.map(|_| next()).transpose()?,
    })
}

/// Upload these staged files in one packed upload, in order, reporting progress under the
/// command's id. Read on the device holding them; elsewhere this answers `WAITING_ON_DEVICE`.
/// None uploads nothing.
async fn upload_staged<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    staged: &[&str],
    device: Option<&str>,
) -> Result<Vec<pin_sia::Uploaded>, String> {
    if staged.is_empty() {
        return Ok(Vec::new());
    }
    let here = ctx.staging_of(device).ok_or(WAITING_ON_DEVICE)?;
    let mut readers = Vec::new();
    let mut total = 0;
    for staged_id in staged {
        total += here.size(staged_id).await?.unwrap_or(0);
        readers.push(here.reader(staged_id).await?);
    }
    ctx.progress.start(id, pin_sia::packed_upload_shards(total));
    let progress = ctx.progress.clone();
    let shard_of = id.to_string();
    let on_shard: pin_sia::ShardCallback = Arc::new(move || progress.sent(&shard_of));
    let uploaded = ctx.publisher.upload(readers, Some(on_shard)).await;
    ctx.progress.end(id);
    let uploaded = uploaded?;
    if uploaded.len() != staged.len() {
        return Err("the upload answered too few objects".into());
    }
    Ok(uploaded)
}

/// The steps of creating a channel, in order. Each can run again after a crash:
///
/// 1. UPLOAD the picked images, in one packed upload, and record them — only on the device
///    holding them, when there are any.
/// 2. COMMIT the channel's first manifest, unless the doc already holds one for it, and
///    record that it is committed. A cancel is honoured up to here and refused after.
/// 3. RECORD the channel as owned, watched and, when its directory lists it, followed
///    (`api::own_channel_writes`) — after the commit, since an owned channel is one the
///    directory advertises and readers must find its manifest.
/// 4. RELEASE the staged images, on the device holding them.
async fn create_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
) -> Result<(), String> {
    let Work::CreateChannel {
        channel_id,
        name,
        description,
        visibility,
        show_on_profile,
        avatar,
        cover,
        created_at,
        device,
        upload,
        committed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let k = pin_derive::created_channel_key(&ctx.app_key, id);
    if pin_crypto::channel_id(&k) != channel_id {
        return Err(format!("command {id} does not name channel {channel_id}"));
    }

    // 1. Upload.
    let upload = match upload {
        Some(upload) => upload,
        None => {
            let upload =
                upload_channel_images(ctx, id, avatar.as_ref(), cover.as_ref(), device.as_deref())
                    .await?;
            if let Work::CreateChannel { upload: slot, .. } = &mut pending.work {
                *slot = Some(upload.clone());
            }
            write_pending(ctx, id, &pending).await?;
            upload
        }
    };

    // 2. Commit.
    if !committed {
        if cancelled_now(ctx, id).await {
            let mut cancelled = pending.clone();
            cancelled.cancelled = true;
            return cancel_create_channel(ctx, &cancelled).await;
        }
        if own_manifest(ctx, &channel_id, &k).await.is_none() {
            let visibility = match visibility.as_str() {
                "private" => pin_manifest::ChannelVisibility::Private,
                "secret" => pin_manifest::ChannelVisibility::Secret,
                _ => pin_manifest::ChannelVisibility::Public,
            };
            let manifest = pin_manifest::create_channel(
                pin_manifest::NewChannel {
                    name: name.clone(),
                    description,
                    comments: None,
                    visibility: Some(visibility),
                    author_pubkey: pin_sia::public_key(&ctx.app_key),
                    author_did_dht: Some(crate::own_did(&ctx.app_key)),
                    avatar: upload.avatar,
                    cover: upload.cover,
                },
                &created_at,
            );
            let json =
                serde_json::to_string(&manifest).map_err(|e| format!("encode manifest: {e}"))?;
            ctx.publisher.commit(&k, &json).await?;
        }
        if let Work::CreateChannel {
            committed: slot, ..
        } = &mut pending.work
        {
            *slot = true;
        }
        write_pending(ctx, id, &pending).await?;
    }

    // 3. Record.
    let (_, writes) = crate::api::own_channel_writes(
        &ctx.app_key,
        &k,
        &name,
        &visibility,
        show_on_profile,
        &created_at,
    )
    .map_err(|e| e.message)?;
    for write in writes {
        if let crate::api::Write::Put {
            collection,
            rkey,
            value,
        } = write
        {
            write_record(
                &ctx.doc,
                ctx.author_id,
                &collection,
                &rkey,
                value.into_bytes(),
            )
            .await?;
        }
    }
    ctx.asks.publish_directory();
    ctx.asks.engage();
    ctx.asks.climb();

    // 4. Release.
    release_picks(ctx, &pending.work).await
}

/// Upload a channel's picked images in one packed upload, the avatar first, as its manifest
/// will name them. Neither picked uploads nothing.
async fn upload_channel_images<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    avatar: Option<&ImagePick>,
    cover: Option<&ImagePick>,
    device: Option<&str>,
) -> Result<ChannelUpload, String> {
    let staged: Vec<&str> = avatar
        .iter()
        .chain(cover.iter())
        .map(|p| p.staged_id.as_str())
        .collect();
    let uploaded = upload_staged(ctx, id, &staged, device).await?;
    let objects = uploaded.iter().map(|u| u.id.clone()).collect();
    let mut uploaded = uploaded.into_iter();
    let mut image = |pick: Option<&ImagePick>| {
        pick.map(|p| {
            uploaded
                .next()
                .map(|u| pin_manifest::ChannelImage {
                    item_url: u.item_url,
                    mime_type: p.mime_type.clone(),
                    content_hash: Some(u.content_hash),
                    byte_size: Some(u.byte_size),
                })
                .ok_or("the upload answered too few objects")
        })
        .transpose()
    };
    Ok(ChannelUpload {
        avatar: image(avatar)?,
        cover: image(cover)?,
        objects,
    })
}

/// The steps of a channel edit, in order. Each can run again after a crash:
///
/// 1. UPLOAD the picked images, in one packed upload, and record them — only on the device
///    holding them, when there are any.
/// 2. Wait while an EARLIER edit of the same channel is pending: the loop does not run
///    commands in the order they were accepted, and an older edit committed last would
///    put back what a newer one changed.
/// 3. RECORD the images the edit replaces or clears, then COMMIT the edited manifest
///    (`pin_manifest::edit_channel`), and record that it is committed. A cancel is honoured
///    up to here and refused after.
/// 4. RENAME the owned channel's record when the name changed.
/// 5. FREE what step 3 recorded, less anything referenced now. What fails stays recorded.
/// 6. RELEASE the staged images, on the device holding them.
///
/// A channel deleted meanwhile has nothing to edit: the upload is given back and the
/// command ends.
async fn edit_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::EditChannel {
        channel_id,
        name,
        description,
        comments,
        avatar,
        cover,
        device,
        upload,
        removed,
        committed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let Some(owned) = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
    else {
        log::info!("curator pending: {channel_id} is no longer owned; its edit is dropped");
        return cancel_edit_channel(ctx, &pending).await;
    };
    let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)
        .ok_or_else(|| format!("{channel_id}: not a channel key"))?;

    // 1. Upload.
    let upload = match upload {
        Some(upload) => upload,
        None => {
            let upload = upload_channel_images(
                ctx,
                id,
                avatar.as_ref().and_then(ChannelImageChange::pick),
                cover.as_ref().and_then(ChannelImageChange::pick),
                device.as_deref(),
            )
            .await?;
            if let Work::EditChannel { upload: slot, .. } = &mut pending.work {
                *slot = Some(upload.clone());
            }
            write_pending(ctx, id, &pending).await?;
            upload
        }
    };

    let mut removed = removed;
    if !committed {
        if cancelled_now(ctx, id).await {
            let mut cancelled = pending.clone();
            cancelled.cancelled = true;
            return cancel_edit_channel(ctx, &cancelled).await;
        }
        // 2. Wait for an earlier edit of the same channel.
        let earlier = list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await?
            .into_iter()
            .any(|(other, p)| {
                other != id
                    && !p.cancelled
                    && matches!(&p.work, Work::EditChannel { channel_id: c, .. } if c == &channel_id)
                    && (p.at.as_str(), other.as_str()) < (pending.at.as_str(), id)
            });
        if earlier {
            return Err(WAITING_ON_EARLIER_EDIT.into());
        }

        // 3. Record what it replaces, then commit.
        let current = own_manifest(ctx, &channel_id, &k)
            .await
            .ok_or_else(|| format!("{channel_id}: manifest will not open"))?;
        let edited = pin_manifest::edit_channel(
            &current,
            pin_manifest::ChannelPatch {
                name: name.clone(),
                description,
                avatar: upload.avatar.clone(),
                cover: upload.cover.clone(),
                remove_avatar: avatar == Some(ChannelImageChange::Remove),
                remove_cover: cover == Some(ChannelImageChange::Remove),
                comments,
            },
            now,
        );
        if removed.is_none() {
            // Its own upload is never what it replaces: a step run again after its commit
            // finds the manifest already naming it.
            let made: HashSet<&String> = upload.objects.iter().collect();
            let replaced: Vec<String> = edited
                .reclaim_urls
                .iter()
                .filter_map(|url| share_url_object_id(url))
                .filter(|o| !made.contains(o))
                .collect();
            if let Work::EditChannel { removed: slot, .. } = &mut pending.work {
                *slot = Some(replaced.clone());
            }
            write_pending(ctx, id, &pending).await?;
            removed = Some(replaced);
        }
        let json =
            serde_json::to_string(&edited.manifest).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(&k, &json).await?;
        if let Work::EditChannel {
            committed: slot, ..
        } = &mut pending.work
        {
            *slot = true;
        }
        write_pending(ctx, id, &pending).await?;
    }

    // 4. Rename.
    if let Some(name) = &name {
        if &owned.record.name != name {
            let mut record = owned.record.clone();
            record.name = name.clone();
            let json = serde_json::to_vec(&record).map_err(|e| format!("encode channel: {e}"))?;
            let sealed = pin_crypto::encrypt(&pin_derive::settings_key(&ctx.app_key), &json)?;
            write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::OWN_CHANNEL_COLLECTION,
                &channel_id,
                sealed.into_bytes(),
            )
            .await?;
        }
    }
    ctx.asks.publish_directory();

    // 5. Free.
    let removed = removed.unwrap_or_default();
    let failed = free(ctx, &settings, &removed).await?;
    if !failed.is_empty() {
        if let Work::EditChannel { removed: slot, .. } = &mut pending.work {
            *slot = Some(failed.clone());
        }
        write_pending(ctx, id, &pending).await?;
        return Err(format!(
            "{} replaced image(s) not deleted yet",
            failed.len()
        ));
    }

    // 6. Release.
    release_picks(ctx, &pending.work).await
}

/// What a block or unblock says while an earlier one of the same person is still pending.
pub const WAITING_ON_EARLIER_BLOCK: &str = "waiting on an earlier block or unblock of this person";

/// Whether a block or unblock of `did` accepted before this one is still pending. The loop
/// does not run commands in the order they were accepted, and block, unblock, block must
/// land in that order.
async fn earlier_block_pending<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    at: &str,
    did: &str,
) -> Result<bool, String> {
    Ok(list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
        .await?
        .into_iter()
        .any(|(other, p)| {
            other != id
                && !p.cancelled
                && matches!(&p.work, Work::Block { did: d, .. } | Work::Unblock { did: d, .. } if d == did)
                && (p.at.as_str(), other.as_str()) < (at, id)
        }))
}

/// Run each named step not yet done, recording each as it lands. Every step is safe to run
/// again, which covers the gap between one landing and its name being recorded.
macro_rules! step {
    ($ctx:expr, $id:expr, $pending:expr, $name:expr, $body:expr) => {{
        let name: String = $name;
        let done = match &$pending.work {
            Work::Block { done, .. } | Work::Unblock { done, .. } => done.contains(&name),
            _ => false,
        };
        if !done {
            $body;
            if let Work::Block { done, .. } | Work::Unblock { done, .. } = &mut $pending.work {
                done.push(name);
            }
            write_pending($ctx, $id, &$pending).await?;
        }
    }};
}

/// Send a command through the API as this identity, as the frontend would: the rules for
/// following, watching and reposting live there once. A command refused is an error.
async fn send<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    command: serde_json::Value,
    now: &str,
) -> Result<serde_json::Value, String> {
    let request = serde_json::json!({ "id": id, "command": command }).to_string();
    let answer: serde_json::Value =
        serde_json::from_str(&crate::api::call(&ctx.gestures(), &request, now).await)
            .map_err(|e| format!("answer: {e}"))?;
    match answer.get("error") {
        Some(e) => Err(format!("{}: {}", command["verb"], e["message"])),
        None => Ok(answer["ok"].clone()),
    }
}

/// A command id of this one's own, for a command it sends: the same on every run, so a
/// resend is the same act.
fn sub_id(id: &str, part: &str) -> String {
    let joined = format!("{id}-{part}");
    if pin_derive::valid_command_id(&joined) {
        joined
    } else {
        // Too long, or a part with a character an id may not hold: a short hash of it.
        let hash = pin_crypto::content_hash(joined.as_bytes());
        let tail: String = hash
            .chars()
            .rev()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(16)
            .collect();
        format!("{}-{tail}", &id[..id.len().min(40)])
    }
}

/// The steps of a block, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier block or unblock of the same person is pending.
/// 2. Work out what the block takes (`block_undo`) and record it here, then write the block
///    record — from which moment nothing of theirs is taken in. A block already standing
///    when this one first runs is left as it is, with what it took; this one ends.
/// 3. UNFOLLOW them, as a person and each channel of theirs followed.
/// 4. WITHDRAW this identity's likes on their things. Its pins of them stay kept, and the pin
///    reconciler withdraws their endorsements and holds them off while the block stands.
/// 5. Take this identity's REPOSTS of them down, each as an `unrepost` command.
/// 6. REMOVE them from the members-only channels named.
/// 7. LEAVE their members-only channels named: unwatched, and a withdrawal knocked to them.
async fn block<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::Block {
        did,
        remove_from,
        leave,
        undo,
        ..
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_block_pending(ctx, id, &pending.at, &did).await? {
        return Err(WAITING_ON_EARLIER_BLOCK.into());
    }
    let undo = match undo {
        Some(undo) => undo,
        None => {
            if !matches!(
                crate::receipts::held_at(
                    &ctx.doc,
                    &ctx.blobs,
                    ctx.author_id,
                    pin_derive::BLOCK_COLLECTION,
                    &did
                )
                .await?,
                crate::receipts::Held::Absent
            ) {
                log::info!("curator pending: {did} is already blocked");
                return Ok(());
            }
            let undo = block_undo(ctx, &did, &remove_from, &leave).await?;
            if let Work::Block { undo: slot, .. } = &mut pending.work {
                *slot = Some(undo.clone());
            }
            write_pending(ctx, id, &pending).await?;
            undo
        }
    };
    crate::moderation::block(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &did,
        &pending.at,
        &undo,
    )
    .await?;
    ctx.asks.engage();

    step!(ctx, id, pending, "follows".into(), {
        if undo.person {
            send(
                ctx,
                &sub_id(id, "person"),
                serde_json::json!({ "verb": "unfollow-person", "did": did }),
                now,
            )
            .await?;
        }
        for edge in &undo.follows {
            send(
                ctx,
                &sub_id(id, &format!("follow-{}", edge.channel_id)),
                serde_json::json!({ "verb": "unfollow-channel", "channelID": edge.channel_id }),
                now,
            )
            .await?;
        }
    });
    step!(ctx, id, pending, "likes".into(), {
        let gestures = ctx.gestures();
        for like in &undo.likes {
            crate::gesture::withdraw(&gestures, "like", &like_target(like)).await?;
        }
        // Pins of their things stay kept and stop being endorsed: the pin reconciler leaves
        // out whoever is blocked, and puts them back when the block is lifted.
        ctx.asks.publish_directory();
    });
    for (i, r) in undo.reposts.iter().enumerate() {
        step!(ctx, id, pending, format!("repost:{i}"), {
            send(
                ctx,
                &sub_id(id, &format!("unrepost-{i}")),
                serde_json::json!({
                    "verb": "unrepost",
                    "channelID": r.channel_id,
                    "target": r.repost.address(),
                }),
                now,
            )
            .await?;
        });
    }
    for channel_id in &undo.members {
        step!(ctx, id, pending, format!("member:{channel_id}"), {
            crate::members::remove(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                channel_id,
                &did,
                now,
                &ctx.asks,
            )
            .await?;
        });
    }
    for left in &undo.left {
        step!(ctx, id, pending, format!("left:{}", left.channel_id), {
            send(
                ctx,
                &sub_id(id, &format!("unwatch-{}", left.channel_id)),
                serde_json::json!({ "verb": "unwatch", "channelID": left.channel_id }),
                now,
            )
            .await?;
            let k = pin_crypto::channel_key_from_base64(&left.channel_key)
                .ok_or_else(|| format!("{}: not a channel key", left.channel_id))?;
            crate::access::request_access(
                &ctx.doc,
                ctx.author_id,
                &ctx.app_key,
                &k,
                &left.did_dht,
                true,
                now,
                &ctx.asks,
            )
            .await?;
        });
    }
    Ok(())
}

/// The steps of an unblock, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier block or unblock of the same person is pending.
/// 2. Copy what the block took out of its record, here — nothing, when no block stands.
/// 3. LIFT the block.
/// 4. FOLLOW them again as the block found them, LIKE again what it took back, and REPOST
///    again in each channel that carried a repost, circulated now. Removed members and
///    channels left are not put back: a removal re-keyed the channel and a leave was a
///    withdrawal they acted on, so getting either back is an invitation or a request.
async fn unblock<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::Unblock { did, undo, .. } = pending.work.clone() else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_block_pending(ctx, id, &pending.at, &did).await? {
        return Err(WAITING_ON_EARLIER_BLOCK.into());
    }
    let undo = match undo {
        Some(undo) => undo,
        None => {
            let held = read_record(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::BLOCK_COLLECTION,
                &did,
            )
            .await?;
            let undo = held
                .and_then(|raw| serde_json::from_slice::<crate::moderation::Block>(&raw).ok())
                .map(|b| b.undo)
                .unwrap_or_default();
            if let Work::Unblock { undo: slot, .. } = &mut pending.work {
                *slot = Some(undo.clone());
            }
            write_pending(ctx, id, &pending).await?;
            undo
        }
    };
    crate::moderation::unblock(&ctx.doc, ctx.author_id, &did).await?;
    ctx.asks.engage();

    step!(ctx, id, pending, "follows".into(), {
        if undo.person {
            send(
                ctx,
                &sub_id(id, "person"),
                serde_json::json!({ "verb": "follow-person", "did": did }),
                now,
            )
            .await?;
        }
        for edge in &undo.follows {
            send(
                ctx,
                &sub_id(id, &format!("follow-{}", edge.channel_id)),
                serde_json::json!({
                    "verb": "follow-channel",
                    "author": edge.did_dht,
                    "channelID": edge.channel_id,
                }),
                now,
            )
            .await?;
        }
    });
    step!(ctx, id, pending, "likes".into(), {
        let gestures = ctx.gestures();
        for like in &undo.likes {
            // Found by the reference only a like on something public carries, which names
            // the person blocked: the reference put back is theirs.
            crate::gesture::endorse(
                &gestures,
                "like",
                &like_target(like),
                like.content_hash.as_deref().unwrap_or_default(),
                Some(&did),
                now,
            )
            .await?;
        }
    });
    for (i, r) in undo.reposts.iter().enumerate() {
        step!(ctx, id, pending, format!("repost:{i}"), {
            let mut command = serde_json::json!({
                "verb": "repost",
                "channelID": r.channel_id,
                "target": r.repost.address(),
            });
            if let Some(name) = &r.repost.cached_name {
                command["cachedName"] = name.clone().into();
            }
            if let Some(hash) = &r.content_hash {
                command["contentHash"] = hash.clone().into();
            }
            send(ctx, &sub_id(id, &format!("repost-{i}")), command, now).await?;
        });
    }
    Ok(())
}

fn like_target(like: &crate::moderation::UndoneLike) -> crate::gesture::Endorsed {
    crate::gesture::Endorsed::Post {
        channel_id: like.channel_id.clone(),
        published_at: like.published_at.clone(),
        attachment: like.attachment.clone(),
    }
}

/// What blocking `did` takes from this identity's relations with them, out of what it
/// holds: following them as a person and their channels, likes on their public things,
/// and this identity's reposts of their posts and comments — with the channels to remove
/// them from and leave, as asked.
///
/// A like is found by the reference it names, which only a like on something PUBLIC
/// carries: a like on a members-only post, or on one of their comments, names a subject
/// hash alone and cannot be told apart here, so it stays.
async fn block_undo<P: Publisher>(
    ctx: &PendingContext<P>,
    did: &str,
    remove_from: &[String],
    leave: &[String],
) -> Result<crate::moderation::Undo, String> {
    use crate::moderation::{FollowEdge, LeftChannel, UndoneLike, UndoneRepost};
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;

    let mut held = HashMap::new();
    for rkey in list_rkeys(&ctx.doc, ctx.author_id, pin_derive::ENDORSE_COLLECTION).await? {
        if let Some(raw) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &rkey,
        )
        .await?
        {
            if let Ok(e) = serde_json::from_slice::<pin_engagement::Endorsement>(&raw) {
                held.insert(rkey, e);
            }
        }
    }
    let mut likes: Vec<UndoneLike> = held
        .values()
        .filter(|e| e.kind == "like")
        .filter_map(|e| {
            let r = e.reference.as_ref().filter(|r| r.did_dht == did)?;
            Some(UndoneLike {
                channel_id: r.channel_id.clone(),
                published_at: r.published_at.clone()?,
                content_hash: Some(e.version.clone()).filter(|v| !v.is_empty()),
                attachment: r.attachment.clone(),
            })
        })
        .collect();
    likes.sort_by(|a, b| {
        (&a.channel_id, &a.published_at, &a.attachment).cmp(&(
            &b.channel_id,
            &b.published_at,
            &b.attachment,
        ))
    });

    let mut reposts = Vec::new();
    for owned in &settings.own_channels {
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.record.channel_key) else {
            continue;
        };
        let Some(manifest) = own_manifest(ctx, &owned.channel_id, &k).await else {
            continue;
        };
        for repost in manifest.reposts.iter().flatten() {
            let by_them =
                repost.did_dht == did || repost.comment.as_ref().is_some_and(|c| c.actor == did);
            if !by_them {
                continue;
            }
            let target = match &repost.comment {
                Some(c) => crate::gesture::Endorsed::Comment {
                    actor: c.actor.clone(),
                    created_at: c.created_at.clone(),
                },
                None => crate::gesture::Endorsed::Post {
                    channel_id: repost.channel_id.clone(),
                    published_at: repost.published_at.clone(),
                    attachment: None,
                },
            };
            reposts.push(UndoneRepost {
                channel_id: owned.channel_id.clone(),
                repost: repost.clone(),
                content_hash: held
                    .get(&crate::gesture::endorse_rkey("repost", &target))
                    .map(|e| e.version.clone())
                    .filter(|v| !v.is_empty()),
            });
        }
    }

    let mut left = Vec::new();
    for channel_id in leave {
        let Some(watch) = settings
            .watches
            .iter()
            .find(|w| &w.channel_id == channel_id)
        else {
            continue;
        };
        let name = crate::open_cached_manifest(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &ctx.app_key,
            channel_id,
            &watch.record.channel_key,
            &watch.record.author,
        )
        .await
        .map(|m| m.name)
        .unwrap_or_else(|| channel_id.clone());
        left.push(LeftChannel {
            channel_id: channel_id.clone(),
            channel_key: watch.record.channel_key.clone(),
            did_dht: watch.record.author.clone(),
            name,
        });
    }

    Ok(crate::moderation::Undo {
        person: settings.followed_people.iter().any(|p| p.did == did),
        follows: settings
            .followed_channels
            .iter()
            .filter(|f| f.record.author == did)
            .map(|f| FollowEdge {
                did_dht: did.to_string(),
                channel_id: f.channel_id.clone(),
            })
            .collect(),
        likes,
        reposts,
        members: remove_from.to_vec(),
        left,
    })
}

/// What a pin or unpin says while an earlier pin or unpin of the same thing is pending.
pub const WAITING_ON_EARLIER_PIN: &str = "waiting on an earlier pin or unpin of the same thing";

/// Whether a pin or unpin of `target` accepted before this one is pending. The loop does not
/// run commands in the order they were accepted, so each waits for the one before it: a pin
/// then an unpin ends unpinned, whichever the loop reaches first.
async fn earlier_pin_pending<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    at: &str,
    target: &crate::pins::PinTarget,
) -> Result<bool, String> {
    Ok(list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
        .await?
        .iter()
        .any(|(other, p)| {
            other != id
                && (p.at.as_str(), other.as_str()) < (at, id)
                && p.work.pin_target() == Some(target)
        }))
}

/// The key and author of a channel this identity can read: one of its own, one it reads, or
/// one a visit recorded. Nothing on a screen names a channel outside those.
async fn channel_to_read<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    channel_id: &str,
) -> Option<([u8; 32], String)> {
    if let Some(own) = settings
        .own_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
    {
        let k = pin_crypto::channel_key_from_base64(&own.record.channel_key)?;
        return Some((k, crate::own_did(&ctx.app_key)));
    }
    let view = crate::SettingsView::from(settings);
    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, &view).await;
    if let Some(c) = reading.channels.iter().find(|c| c.channel_id == channel_id) {
        if let (Some(k), Some(author)) = (
            pin_crypto::channel_key_from_base64(&c.channel_key),
            c.did_dht.clone(),
        ) {
            return Some((k, author));
        }
    }
    let sighted =
        crate::sightings::channel_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id).await?;
    Some((
        pin_crypto::channel_key_from_base64(&sighted.channel_key)?,
        sighted.author,
    ))
}

/// The pin record `target` names, read now, with no objects yet: the post — from the doc
/// when it is one of this identity's, its source — or a file of it, or a comment under it, or
/// a file of that, from a read of the channel. An error when it is not there to pin, which
/// the command shows and retries until it is cancelled.
async fn found_pin<P: Publisher>(
    ctx: &PendingContext<P>,
    settings: &crate::settings::Settings,
    target: &crate::pins::PinTarget,
    pinned_at: &str,
    now: &str,
) -> Result<crate::pins::PinnedRecord, String> {
    use crate::pins::{
        PinOrigin, PinnedChannel, PinnedRecord, LIBRARY_CHANNEL_ID, LIBRARY_CHANNEL_NAME,
    };
    let channel_id = &target.channel_id;
    let owned = settings
        .own_channels
        .iter()
        .find(|c| &c.channel_id == channel_id);
    let (manifest, author, conversations) = match (owned, &target.comment) {
        (Some(o), None) => {
            let k = pin_crypto::channel_key_from_base64(&o.record.channel_key)
                .ok_or_else(|| format!("{channel_id}: not a channel key"))?;
            let m = own_manifest(ctx, channel_id, &k)
                .await
                .ok_or_else(|| format!("{channel_id}: manifest will not open"))?;
            (m, crate::own_did(&ctx.app_key), None)
        }
        _ => {
            let (k, author) = channel_to_read(ctx, settings, channel_id)
                .await
                .ok_or_else(|| format!("{channel_id}: no key held for this channel"))?;
            match ctx.publisher.read_channel(&k, &author, now).await {
                crate::ChannelVisit::Read {
                    manifest,
                    conversations,
                    ..
                } => (
                    serde_json::from_value(manifest)
                        .map_err(|e| format!("{channel_id}: manifest will not read: {e}"))?,
                    author,
                    conversations,
                ),
                crate::ChannelVisit::Unreachable { reason } => {
                    return Err(format!("{channel_id}: could not be read: {reason}"))
                }
                crate::ChannelVisit::Gone { .. } => {
                    return Err(format!("{channel_id}: the channel is gone"))
                }
                _ => {
                    return Err(format!(
                        "{channel_id}: its posts are not readable from here"
                    ))
                }
            }
        }
    };
    let pin_manifest::ChannelManifest { name, items, .. } = manifest;
    let post = items
        .into_iter()
        .find(|i| i.published_at == target.published_at);
    let library = PinnedChannel {
        author_handle: String::new(),
        channel_id: LIBRARY_CHANNEL_ID.into(),
        name: LIBRARY_CHANNEL_NAME.into(),
    };
    let record = |item, channel, origin| PinnedRecord {
        item,
        channel,
        object_id: String::new(),
        attachment_object_ids: Vec::new(),
        origin,
        pinned_at: pinned_at.into(),
    };
    let origin = |comment: Option<&crate::pins::PinComment>, file_hash: Option<&String>| {
        Some(PinOrigin {
            channel_id: channel_id.clone(),
            published_at: target.published_at.clone(),
            comment_actor: comment.map(|c| c.actor.clone()),
            comment_created_at: comment.map(|c| c.created_at.clone()),
            comment_file_hash: file_hash.cloned(),
        })
    };
    const NOT_THERE: &str = "the post is not in its channel";
    match (&target.comment, &target.file) {
        (None, None) => Ok(record(
            post.ok_or(NOT_THERE)?,
            PinnedChannel {
                author_handle: author,
                channel_id: channel_id.clone(),
                name,
            },
            None,
        )),
        (None, Some(hash)) => {
            let post = post.ok_or(NOT_THERE)?;
            let att = post
                .attachments
                .iter()
                .flatten()
                .find(|a| a.content_hash.as_ref() == Some(hash))
                .ok_or("the file is not in its post")?;
            Ok(record(
                crate::pins::item_from_attachment(att, pinned_at),
                library,
                origin(None, None),
            ))
        }
        (Some(c), file) => {
            let comment = conversations
                .iter()
                .flat_map(|m| m.values())
                .flat_map(|conv| conv.comments.iter())
                .find(|e| e.actor == c.actor && e.created_at == c.created_at)
                .ok_or("the comment is not in its post's conversation")?;
            let item = match file {
                None => crate::pins::item_from_comment(comment, pinned_at)
                    .ok_or("the comment's words have no object to keep yet")?,
                Some(hash) => crate::pins::item_from_comment_file(
                    comment
                        .attachments
                        .iter()
                        .find(|a| &a.content_hash == hash)
                        .ok_or("the file is not in its comment")?,
                    pinned_at,
                ),
            };
            Ok(record(item, library, origin(Some(c), file.as_ref())))
        }
    }
}

/// Whether two pins keep the same version: by content hash when both have one — repack
/// rewrites the URL of the copy kept — and by URL otherwise.
fn same_version(a: &pin_manifest::ItemRef, b: &pin_manifest::ItemRef) -> bool {
    match (&a.content_hash, &b.content_hash) {
        (Some(x), Some(y)) => x == y,
        _ => a.item_url == b.item_url,
    }
}

/// The steps of a pin, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier pin or unpin of the same thing is pending.
/// 2. FIND what the target names, read now, and PIN its bytes — the item and every file of
///    it — into this identity's scope, recording the record to write. Something already kept
///    as it reads now ends here: a library copy is kept once, and a post's pin is current.
/// 3. RECORD what a pin of an earlier version of the post holds and this one does not.
/// 4. WRITE the pin, unless a cancel has landed: from here it is kept. The directory pass
///    endorses it (`pins::reconcile_endorsements`).
/// 5. DELETE what step 3 recorded, less anything referenced now. What fails stays recorded.
async fn pin<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::Pin {
        target,
        pinned_at,
        pin: found,
        removed,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_pin_pending(ctx, id, &pending.at, &target).await? {
        return Err(WAITING_ON_EARLIER_PIN.into());
    }
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let held = crate::pins::pin_of(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key, &target)
        .await?
        .map(|(_, p)| p);

    // 2. Find and pin.
    let record = match found {
        Some(r) => r,
        None => {
            let mut r = found_pin(ctx, &settings, &target, &pinned_at, now).await?;
            if let Some(h) = &held {
                let library = h.channel.channel_id == crate::pins::LIBRARY_CHANNEL_ID;
                if library || same_version(&h.item, &r.item) {
                    return Ok(());
                }
            }
            r.object_id = ctx.publisher.pin_object(&r.item.item_url).await?;
            let urls: Vec<String> = r
                .item
                .attachments
                .iter()
                .flatten()
                .map(|a| a.url.clone())
                .collect();
            for url in urls {
                r.attachment_object_ids
                    .push(ctx.publisher.pin_object(&url).await?);
            }
            if let Work::Pin { pin: slot, .. } = &mut pending.work {
                *slot = Some(r.clone());
            }
            write_pending(ctx, id, &pending).await?;
            r
        }
    };

    // 3. Record.
    let removed = match removed {
        Some(r) => r,
        None => {
            let keeps = record.object_ids();
            let r: Vec<String> = held
                .iter()
                .flat_map(|h| h.object_ids())
                .filter(|o| !keeps.contains(o))
                .collect();
            if !r.is_empty() {
                if let Work::Pin { removed: slot, .. } = &mut pending.work {
                    *slot = Some(r.clone());
                }
                write_pending(ctx, id, &pending).await?;
            }
            r
        }
    };

    // 4. Write.
    if cancelled_now(ctx, id).await {
        let mut cancelled = pending.clone();
        cancelled.cancelled = true;
        return cancel(ctx, &cancelled).await;
    }
    crate::pins::write_pin(&ctx.doc, ctx.author_id, &ctx.app_key, &record).await?;
    ctx.asks.publish_directory();

    // 5. Delete.
    if !removed.is_empty() {
        let failed = free(ctx, &settings, &removed).await?;
        if !failed.is_empty() {
            if let Work::Pin { removed: slot, .. } = &mut pending.work {
                *slot = Some(failed.clone());
            }
            write_pending(ctx, id, &pending).await?;
            return Err(format!("{} object(s) not deleted yet", failed.len()));
        }
    }
    Ok(())
}

/// Give back what a cancelled pin pinned, less anything referenced now — which, once its
/// record is written, is all of it: a pin that landed stays, and an unpin takes it.
async fn cancel_pin<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    let Work::Pin { pin: Some(p), .. } = &pending.work else {
        return Ok(());
    };
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let failed = free(ctx, &settings, &p.object_ids()).await?;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} pinned object(s) not given back yet",
            failed.len()
        ))
    }
}

/// The steps of an unpin, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier pin or unpin of the same thing is pending.
/// 2. RECORD what the pin holds, then DELETE its record. The directory pass withdraws its
///    endorsement. Nothing kept is nothing to do.
/// 3. DELETE what step 2 recorded, less anything referenced now: a post or another pin that
///    holds one of them keeps it. What fails stays recorded.
async fn unpin<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
) -> Result<(), String> {
    let Work::Unpin { target, removed } = pending.work.clone() else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_pin_pending(ctx, id, &pending.at, &target).await? {
        return Err(WAITING_ON_EARLIER_PIN.into());
    }
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let held =
        crate::pins::pin_of(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key, &target).await?;

    // 2. Record, then delete.
    let removed = match removed {
        Some(r) => r,
        None => {
            let r: Vec<String> = held.iter().flat_map(|(_, p)| p.object_ids()).collect();
            if let Work::Unpin { removed: slot, .. } = &mut pending.work {
                *slot = Some(r.clone());
            }
            write_pending(ctx, id, &pending).await?;
            r
        }
    };
    if let Some((rkey, _)) = held {
        delete_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::PINNED_COLLECTION,
            &rkey,
        )
        .await?;
        ctx.asks.publish_directory();
    }

    // 3. Delete.
    if !removed.is_empty() {
        let failed = free(ctx, &settings, &removed).await?;
        if !failed.is_empty() {
            if let Work::Unpin { removed: slot, .. } = &mut pending.work {
                *slot = Some(failed.clone());
            }
            write_pending(ctx, id, &pending).await?;
            return Err(format!("{} object(s) not deleted yet", failed.len()));
        }
    }
    Ok(())
}

/// Whether a channel pin or unpin of `channel_id` accepted before this one is pending: each
/// waits for the one before it, as a pin of one post does.
async fn earlier_channel_press_pending<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    at: &str,
    channel_id: &str,
) -> Result<bool, String> {
    Ok(list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
        .await?
        .iter()
        .any(|(other, p)| {
            other != id
                && (p.at.as_str(), other.as_str()) < (at, id)
                && p.work.channel_press() == Some(channel_id)
        }))
}

/// A target as part of a sub-command's id: the whole of it, so no two targets share one —
/// a post and one of its files share a `publishedAt`. `sub_id` hashes what an id cannot hold.
fn target_part(target: &crate::pins::PinTarget) -> String {
    serde_json::to_string(target).expect("a target serializes")
}

/// The steps of a channel pin, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier pin or unpin of the same channel is pending.
/// 2. READ the channel now, and send a `pin` of each post not already kept as it reads and
///    not already pending — each its own pending command, with an id of this one's, so a
///    resend after a crash is the same command and every rule of a pin is the pin's.
async fn pin_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    pending: &Pending,
    now: &str,
) -> Result<(), String> {
    let Work::PinChannel { channel_id } = &pending.work else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_channel_press_pending(ctx, id, &pending.at, channel_id).await? {
        return Err(WAITING_ON_EARLIER_PIN.into());
    }
    let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .ok_or("settings not loaded yet")?;
    let (k, author) = channel_to_read(ctx, &settings, channel_id)
        .await
        .ok_or_else(|| format!("{channel_id}: no key held for this channel"))?;
    let items = match ctx.publisher.read_channel(&k, &author, now).await {
        crate::ChannelVisit::Read { manifest, .. } => {
            serde_json::from_value::<pin_manifest::ChannelManifest>(manifest)
                .map_err(|e| format!("{channel_id}: manifest will not read: {e}"))?
                .items
        }
        crate::ChannelVisit::Unreachable { reason } => {
            return Err(format!("{channel_id}: could not be read: {reason}"))
        }
        crate::ChannelVisit::Gone { .. } => {
            return Err(format!("{channel_id}: the channel is gone"))
        }
        _ => {
            return Err(format!(
                "{channel_id}: its posts are not readable from here"
            ))
        }
    };
    let held = crate::pins::read_pins(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await?
        .pins;
    let pending_pins: Vec<crate::pins::PinTarget> =
        list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await?
            .into_iter()
            .filter(|(_, p)| !p.cancelled)
            .filter_map(|(_, p)| match p.work {
                Work::Pin { target, .. } => Some(target),
                _ => None,
            })
            .collect();
    for item in &items {
        let target = crate::pins::PinTarget {
            channel_id: channel_id.clone(),
            published_at: item.published_at.clone(),
            comment: None,
            file: None,
        };
        let current = held
            .iter()
            .any(|(_, p)| p.target() == target && same_version(&p.item, item));
        if current || pending_pins.contains(&target) {
            continue;
        }
        send(
            ctx,
            &sub_id(id, &format!("pin-{}", target_part(&target))),
            serde_json::json!({ "verb": "pin", "target": target }),
            now,
        )
        .await?;
    }
    Ok(())
}

/// The steps of a channel unpin, in order. Each can run again after a crash:
///
/// 1. Wait while an earlier pin or unpin of the same channel is pending.
/// 2. Send an `unpin` of each post of the channel kept or being pinned — an unpin cancels a
///    pin of the same post still pending. Its files kept on their own, and its comments, stay:
///    those are separate keeps.
async fn unpin_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    pending: &Pending,
    now: &str,
) -> Result<(), String> {
    let Work::UnpinChannel { channel_id } = &pending.work else {
        unreachable!("finish dispatches on the verb");
    };
    if earlier_channel_press_pending(ctx, id, &pending.at, channel_id).await? {
        return Err(WAITING_ON_EARLIER_PIN.into());
    }
    let mut targets: std::collections::BTreeSet<crate::pins::PinTarget> =
        crate::pins::read_pins(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await?
            .pins
            .into_iter()
            .filter(|(_, p)| &p.channel.channel_id == channel_id)
            .map(|(_, p)| p.target())
            .collect();
    targets.extend(
        list_pending(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await?
            .into_iter()
            .filter(|(_, p)| !p.cancelled)
            .filter_map(|(_, p)| match p.work {
                Work::Pin { target, .. }
                    if &target.channel_id == channel_id
                        && target.comment.is_none()
                        && target.file.is_none() =>
                {
                    Some(target)
                }
                _ => None,
            }),
    );
    for target in targets {
        send(
            ctx,
            &sub_id(id, &format!("unpin-{}", target_part(&target))),
            serde_json::json!({ "verb": "unpin", "target": target }),
            now,
        )
        .await?;
    }
    Ok(())
}

/// What a file saved to the library is called: its name without the extension, or the whole
/// name when that leaves nothing.
fn library_title(filename: Option<&str>) -> String {
    let name = filename.unwrap_or_default();
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// The steps of saving a file to the library, in order. Each can run again after a crash:
///
/// 1. UPLOAD the picked file — only on the device holding it — and record the pin it makes.
///    A crash between the upload and the record pays for the upload again.
/// 2. WRITE the pin, unless a cancel has landed: from here it is kept, and an unpin lets it
///    go.
/// 3. RELEASE the staged file, on the device holding it.
async fn save_to_library<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
) -> Result<(), String> {
    let Work::SaveToLibrary {
        file,
        saved_at,
        device,
        pin: recorded,
    } = pending.work.clone()
    else {
        unreachable!("finish dispatches on the verb");
    };
    let PostFile::Staged {
        staged_id,
        mime_type,
        filename,
    } = &file
    else {
        return Err("a library save names a staged file".into());
    };

    // 1. Upload.
    let pin = match recorded {
        Some(pin) => pin,
        None => {
            let uploaded = upload_staged(ctx, id, &[staged_id.as_str()], device.as_deref())
                .await?
                .remove(0);
            let pin = crate::pins::PinnedRecord {
                item: pin_manifest::ItemRef {
                    id: uploaded.id.clone(),
                    item_url: uploaded.item_url,
                    type_: crate::pins::item_type_for_mime(mime_type),
                    title: library_title(filename.as_deref()),
                    summary: None,
                    published_at: saved_at.clone(),
                    mime_type: mime_type.clone(),
                    byte_size: uploaded.byte_size,
                    duration_ms: None,
                    filename: filename.clone(),
                    attachments: None,
                    facets: None,
                    content_hash: Some(uploaded.content_hash),
                    edited_at: None,
                },
                channel: crate::pins::PinnedChannel {
                    author_handle: String::new(),
                    channel_id: crate::pins::LIBRARY_CHANNEL_ID.into(),
                    name: crate::pins::LIBRARY_CHANNEL_NAME.into(),
                },
                object_id: uploaded.id,
                attachment_object_ids: Vec::new(),
                origin: None,
                pinned_at: saved_at.clone(),
            };
            if let Work::SaveToLibrary { pin: slot, .. } = &mut pending.work {
                *slot = Some(pin.clone());
            }
            write_pending(ctx, id, &pending).await?;
            pin
        }
    };

    // 2. Write.
    if cancelled_now(ctx, id).await {
        let mut cancelled = pending.clone();
        cancelled.cancelled = true;
        return cancel(ctx, &cancelled).await;
    }
    crate::pins::write_pin(&ctx.doc, ctx.author_id, &ctx.app_key, &pin).await?;

    // 3. Release.
    release_staged(ctx, &[file], device.as_deref()).await
}

/// Give back what a cancelled library save uploaded — nothing, once its pin is written — and
/// release its staged file.
async fn cancel_save_to_library<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    let Work::SaveToLibrary {
        file, device, pin, ..
    } = &pending.work
    else {
        return Ok(());
    };
    if let Some(pin) = pin {
        let settings = crate::settings::read(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await?
            .ok_or("settings not loaded yet")?;
        let failed = free(ctx, &settings, &pin.object_ids()).await?;
        if !failed.is_empty() {
            return Err(format!(
                "{} uploaded object(s) not given back yet",
                failed.len()
            ));
        }
    }
    release_staged(ctx, std::slice::from_ref(file), device.as_deref()).await
}

/// What an edit says while an earlier edit of the same channel is still pending.
pub const WAITING_ON_EARLIER_EDIT: &str = "waiting on an earlier edit of this channel";

/// Give back what a channel edit's upload made, when its manifest never named it: a
/// cancelled edit (refused once committed), or one whose channel is gone.
async fn cancel_edit_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    release_picks(ctx, &pending.work).await?;
    let Work::EditChannel {
        upload: Some(upload),
        committed: false,
        ..
    } = &pending.work
    else {
        return Ok(());
    };
    let failed = ctx.publisher.delete_objects(upload.objects.clone()).await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} uploaded image(s) not deleted yet",
            failed.len()
        ))
    }
}

/// Release a new or edited channel's staged images, when they are here.
async fn release_picks<P: Publisher>(ctx: &PendingContext<P>, work: &Work) -> Result<(), String> {
    let (picks, device): (Vec<&ImagePick>, _) = match work {
        Work::CreateChannel {
            avatar,
            cover,
            device,
            ..
        } => ([avatar, cover].into_iter().flatten().collect(), device),
        Work::EditChannel {
            avatar,
            cover,
            device,
            ..
        } => (
            [avatar, cover]
                .into_iter()
                .flatten()
                .filter_map(ChannelImageChange::pick)
                .collect(),
            device,
        ),
        _ => return Ok(()),
    };
    if let Some(here) = ctx.staging_of(device.as_deref()) {
        for pick in picks {
            here.remove(&pick.staged_id).await?;
        }
    }
    Ok(())
}

/// Give back what a cancelled channel's upload made. Only reached before the commit — the
/// cancel is refused after it — so nothing names those images yet.
async fn cancel_create_channel<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    release_picks(ctx, &pending.work).await?;
    let Work::CreateChannel {
        upload: Some(upload),
        committed: false,
        ..
    } = &pending.work
    else {
        return Ok(());
    };
    let failed = ctx.publisher.delete_objects(upload.objects.clone()).await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} uploaded image(s) not deleted yet",
            failed.len()
        ))
    }
}

/// Release a profile image save's staged images, when they are here.
async fn release_images<P: Publisher>(ctx: &PendingContext<P>, work: &Work) -> Result<(), String> {
    let Work::SetProfileImages {
        avatar,
        cover,
        device,
        ..
    } = work
    else {
        return Ok(());
    };
    if let Some(here) = ctx.staging_of(device.as_deref()) {
        for change in [avatar, cover].into_iter().flatten() {
            if let ImageChange::Set(staged_id) = change {
                here.remove(staged_id).await?;
            }
        }
    }
    Ok(())
}

/// Give back what a cancelled profile image save's upload made — less any image the profile
/// already names, which the save reached first and which stays. Its staged images are
/// released here when they are here.
async fn cancel_profile_images<P: Publisher>(
    ctx: &PendingContext<P>,
    pending: &Pending,
) -> Result<(), String> {
    release_images(ctx, &pending.work).await?;
    let Work::SetProfileImages {
        upload: Some(upload),
        ..
    } = &pending.work
    else {
        return Ok(());
    };
    let profile = read_profile(ctx).await?;
    let named = [profile.avatar_url, profile.cover_url];
    let made: Vec<String> = [&upload.avatar, &upload.cover]
        .into_iter()
        .flatten()
        .filter(|(_, url)| !named.contains(&Some(url.clone())))
        .map(|(object, _)| object.clone())
        .collect();
    let failed = ctx.publisher.delete_objects(made).await;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} uploaded image(s) not deleted yet",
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
/// 2. COMMIT each chosen channel's manifest with the item. A channel whose manifest already
///    holds the post is not committed again. The author's own pin of it — the author is pin
///    #1 on their own post — follows from the manifest (`pins::reconcile_endorsements`).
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
            let staged: Vec<String> = pending
                .work
                .staged()
                .into_iter()
                .map(String::from)
                .collect();
            let item = upload_post(
                ctx,
                id,
                &body,
                facets.clone(),
                &files,
                &staged,
                device.as_deref(),
                &published_at,
            )
            .await?;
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
    }
    // The author's own pin of the post is the pin reconciler's (`pins::reconcile_endorsements`),
    // which reads it off the manifest just committed.
    ctx.asks.publish_directory();

    // 3. Release.
    release_staged(ctx, &files, device.as_deref()).await
}

/// The steps of an edit, in order. Each can run again after a crash:
///
/// 1. UPLOAD the new version, as a publish does, and record it — stamped edited now.
/// 2. RECORD what replacing the old version frees: its words, and each file the new version
///    drops, with the dropped files' content hashes, whose subjects carry endorsements.
/// 3. COMMIT the channel's manifest with the new version in the old one's place. A manifest
///    already holding the new version is not committed again. The author's own pin follows
///    the new version through the directory pass.
/// 4. WITHDRAW this identity's endorsements on the dropped files.
/// 5. DELETE what step 2 recorded, less anything referenced now. What fails stays recorded.
/// 6. RELEASE the staged files.
///
/// A post gone before its edit lands — deleted, or its channel no longer this identity's —
/// has nothing to edit: what the upload made is given back.
async fn edit_post<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    mut pending: Pending,
    now: &str,
) -> Result<(), String> {
    let Work::EditPost {
        channel_id,
        published_at,
        body,
        facets,
        files,
        device,
        item,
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
    let manifest = match &k {
        Some(k) => Some(
            own_manifest(ctx, &channel_id, k)
                .await
                .ok_or_else(|| format!("{channel_id}: manifest will not open"))?,
        ),
        None => None,
    };
    let old = manifest
        .as_ref()
        .and_then(|m| m.items.iter().find(|i| i.published_at == published_at))
        .cloned();
    let (Some(k), Some(manifest), Some(old)) = (k, manifest, old) else {
        log::warn!("curator pending: {id}: the post in {channel_id} is gone; nothing to edit");
        if let Some(item) = &item {
            give_back(ctx, &files, item).await?;
        }
        if let Some(removed) = &removed {
            free(ctx, &settings, &removed.object_ids).await?;
        }
        return release_staged(ctx, &files, device.as_deref()).await;
    };

    // 1. Upload.
    let item = match item {
        Some(item) => item,
        None => {
            let staged: Vec<String> = pending
                .work
                .staged()
                .into_iter()
                .map(String::from)
                .collect();
            let mut item = upload_post(
                ctx,
                id,
                &body,
                facets.clone(),
                &files,
                &staged,
                device.as_deref(),
                &published_at,
            )
            .await?;
            item.edited_at = Some(now.into());
            if let Work::EditPost { item: slot, .. } = &mut pending.work {
                *slot = Some(item.clone());
            }
            write_pending(ctx, id, &pending).await?;
            item
        }
    };
    let committed = old.id == item.id;

    // 2. Record.
    let removed = match removed {
        Some(removed) => removed,
        None => {
            let kept = item.attachments.iter().flatten();
            let kept_objects: HashSet<&str> = kept
                .clone()
                .filter_map(|a| a.object_id.as_deref())
                .collect();
            let kept_hashes: HashSet<&str> =
                kept.filter_map(|a| a.content_hash.as_deref()).collect();
            let mut object_ids = Vec::new();
            if !committed {
                object_ids.push(old.id.clone());
            }
            let mut attachments = Vec::new();
            for a in old.attachments.iter().flatten() {
                if let Some(object) = &a.object_id {
                    if !kept_objects.contains(object.as_str()) {
                        object_ids.push(object.clone());
                    }
                }
                if let Some(hash) = &a.content_hash {
                    if !kept_hashes.contains(hash.as_str()) {
                        attachments.push(hash.clone());
                    }
                }
            }
            let removed = Removed {
                object_ids,
                attachments,
            };
            if let Work::EditPost { removed: slot, .. } = &mut pending.work {
                *slot = Some(removed.clone());
            }
            write_pending(ctx, id, &pending).await?;
            removed
        }
    };

    // 3. Commit.
    if !committed {
        if cancelled_now(ctx, id).await {
            let mut cancelled = pending.clone();
            cancelled.cancelled = true;
            return cancel(ctx, &cancelled).await;
        }
        let next = pin_manifest::edit_item(&manifest, &old.id, item.clone(), &[], now)?.manifest;
        let json = serde_json::to_string(&next).map_err(|e| format!("encode manifest: {e}"))?;
        ctx.publisher.commit(&k, &json).await?;
    }
    // The author's own pin, against the new version, is the pin reconciler's.
    ctx.asks.publish_directory();

    // 4. Withdraw.
    let dropped: Vec<String> = removed
        .attachments
        .iter()
        .map(|hash| pin_crypto::attachment_subject(&channel_id, &published_at, hash))
        .collect();
    if withdraw_subjects(ctx, &dropped).await? {
        ctx.asks.deliver();
        ctx.asks.publish_directory();
        ctx.asks.engage();
    }

    // 5. Delete.
    if !removed.object_ids.is_empty() {
        let failed = free(ctx, &settings, &removed.object_ids).await?;
        if !failed.is_empty() {
            if let Work::EditPost { removed: slot, .. } = &mut pending.work {
                *slot = Some(Removed {
                    object_ids: failed.clone(),
                    attachments: removed.attachments,
                });
            }
            write_pending(ctx, id, &pending).await?;
            return Err(format!("{} object(s) not deleted yet", failed.len()));
        }
    }

    // 6. Release.
    release_staged(ctx, &files, device.as_deref()).await
}

/// Upload a post's words and picked files in one packed upload and build its item, dated
/// `published_at`. Staged files are read on the device holding them; elsewhere this answers
/// `WAITING_ON_DEVICE`. Reports progress under the command's id while it runs.
#[allow(clippy::too_many_arguments)]
async fn upload_post<P: Publisher>(
    ctx: &PendingContext<P>,
    id: &str,
    body: &str,
    facets: Option<Vec<pin_manifest::Facet>>,
    files: &[PostFile],
    staged: &[String],
    device: Option<&str>,
    published_at: &str,
) -> Result<pin_manifest::ItemRef, String> {
    let mut readers = Vec::with_capacity(files.len() + 1);
    let mut total = 0;
    if !staged.is_empty() {
        let here = ctx.staging_of(device).ok_or(WAITING_ON_DEVICE)?;
        for staged_id in staged {
            total += here.size(staged_id).await?.unwrap_or(0);
            readers.push(here.reader(staged_id).await?);
        }
    }
    // An empty body uploads as one space: Sia refuses an empty object (the day-0
    // probe), and a reader reads the words from `summary`, never from here.
    let words = if body.is_empty() {
        b" ".to_vec()
    } else {
        body.as_bytes().to_vec()
    };
    total += words.len() as u64;
    readers.push(StagedReader::from_bytes(words));
    ctx.progress.start(id, pin_sia::packed_upload_shards(total));
    let progress = ctx.progress.clone();
    let shard_of = id.to_string();
    let on_shard: pin_sia::ShardCallback = Arc::new(move || progress.sent(&shard_of));
    let uploaded = ctx.publisher.upload(readers, Some(on_shard)).await;
    ctx.progress.end(id);
    let uploaded = uploaded?;
    let (words, uploaded_files) = uploaded.split_last().ok_or("the upload answered nothing")?;
    let mut uploaded_files = uploaded_files.iter();
    let mut attachments = Vec::with_capacity(files.len());
    for file in files {
        attachments.push(match file {
            PostFile::Held(held) => held.clone(),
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
    Ok(pin_manifest::build_item_ref(
        &pin_manifest::UploadedItem {
            id: words.id.clone(),
            item_url: words.item_url.clone(),
            byte_size: words.byte_size,
            content_hash: words.content_hash.clone(),
        },
        pin_manifest::ItemDraft {
            type_: Some(pin_manifest::ItemType::Text),
            summary: Some(body.to_string()),
            mime_type: "text/markdown".into(),
            attachments: (!attachments.is_empty()).then_some(attachments),
            facets,
            ..Default::default()
        },
        published_at,
    ))
}

/// The objects an upload made for a post — its words and the files picked for it, never a
/// held file it only names. What giving the upload back deletes.
fn made_by_upload(files: &[PostFile], item: &pin_manifest::ItemRef) -> Vec<String> {
    let mut made = vec![item.id.clone()];
    for (file, attachment) in files.iter().zip(item.attachments.iter().flatten()) {
        if let (PostFile::Staged { .. }, Some(object)) = (file, &attachment.object_id) {
            made.push(object.clone());
        }
    }
    made
}

/// Release a command's staged files, when the device holding them is this one.
async fn release_staged<P: Publisher>(
    ctx: &PendingContext<P>,
    files: &[PostFile],
    device: Option<&str>,
) -> Result<(), String> {
    if let Some(here) = ctx.staging_of(device) {
        for file in files {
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
        /// A command to cancel as soon as one upload lands.
        cancel_after_upload: Option<String>,
        /// Commits still to land and then report failure, as a pass dying after the
        /// commit and before it is recorded would leave things.
        landing_then_failing_commits: usize,
        /// Commits still to fail before one succeeds.
        failing_commits: usize,
        /// Objects whose delete fails.
        failing_deletes: HashSet<String>,
        /// The progress the scene's loop reports, read at every shard.
        watch: Option<Arc<UploadProgress>>,
        /// What it said at each shard.
        seen_progress: Vec<String>,
        /// Marks, commits and deletes, in the order made: `mark <channel>`, `commit
        /// <channel>`, `delete <object>`.
        steps: Vec<String>,
        /// Marks still to fail before one succeeds.
        failing_marks: usize,
        /// Pins still to fail before one succeeds.
        failing_pins: usize,
        /// What reading a channel answers, by channel id: `Unreachable` when not set.
        channels: HashMap<String, crate::ChannelVisit>,
        /// Channels read, in order.
        reads: Vec<String>,
    }

    impl FakePublisher {
        /// Mark a pending command cancelled, as a `cancel` arriving now would.
        async fn mark_cancelled(&self, id: &str) {
            let rkey = pin_derive::pending_rkey(id);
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
                // One "shard" per object: enough to see progress reported.
                if let Some(cb) = &on_shard {
                    cb();
                    let mut s = self.state.lock().unwrap();
                    if let Some(seen) = s.watch.as_ref().map(|w| w.json()) {
                        s.seen_progress.push(seen);
                    }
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
            let cancel = s.cancel_after_upload.take();
            drop(s);
            if let Some(id) = cancel {
                self.mark_cancelled(&id).await;
            }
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
                s.steps
                    .push(format!("commit {}", pin_crypto::channel_id(channel_key)));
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
                self.mark_cancelled(&id).await;
            }
            {
                let mut s = self.state.lock().unwrap();
                if s.landing_then_failing_commits > 0 {
                    s.landing_then_failing_commits -= 1;
                    return Err("the pass died after the commit".into());
                }
            }
            Ok(())
        }

        async fn delete_objects(&self, ids: Vec<String>) -> Vec<String> {
            let mut s = self.state.lock().unwrap();
            let (failed, deleted): (Vec<_>, Vec<_>) = ids
                .into_iter()
                .partition(|id| s.failing_deletes.contains(id));
            s.steps
                .extend(deleted.iter().map(|d| format!("delete {d}")));
            s.deleted.extend(deleted);
            failed
        }

        async fn mark_deleted(&self, channel_key: &[u8; 32]) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            if s.failing_marks > 0 {
                s.failing_marks -= 1;
                return Err("the DHT did not answer".into());
            }
            s.steps
                .push(format!("mark {}", pin_crypto::channel_id(channel_key)));
            Ok(())
        }

        /// The object a share URL names is the URL less its scheme, as a fake share URL is
        /// minted here.
        async fn pin_object(&self, url: &str) -> Result<String, String> {
            let mut s = self.state.lock().unwrap();
            if s.failing_pins > 0 {
                s.failing_pins -= 1;
                return Err("Sia is not reachable".into());
            }
            s.steps.push(format!("pin {url}"));
            Ok(url.trim_start_matches("sia://").to_string())
        }

        async fn read_channel(
            &self,
            channel_key: &[u8; 32],
            _author: &str,
            _now: &str,
        ) -> crate::ChannelVisit {
            let id = pin_crypto::channel_id(channel_key);
            let mut s = self.state.lock().unwrap();
            s.reads.push(id.clone());
            s.channels
                .get(&id)
                .cloned()
                .unwrap_or(crate::ChannelVisit::Unreachable {
                    reason: "nobody answered".into(),
                })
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
        progress: Arc<UploadProgress>,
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
            let progress = Arc::new(UploadProgress::new());
            publisher.state.lock().unwrap().watch = Some(progress.clone());
            Scene {
                me,
                main,
                other,
                publisher,
                progress,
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
                progress: self.progress.clone(),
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
            crate::pins::write_pin(
                &self.me.doc,
                self.me.author_id,
                &self.me.app_key,
                &library_pin(object, None),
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

    /// A file saved to the library as `object`, or kept as a copy of what `origin` names.
    fn library_pin(
        object: &str,
        origin: Option<crate::pins::PinOrigin>,
    ) -> crate::pins::PinnedRecord {
        crate::pins::PinnedRecord {
            item: serde_json::from_value(serde_json::json!({
                "id": object,
                "itemURL": format!("sia://{object}"),
                "type": "file",
                "title": "",
                "publishedAt": format!("kept-{object}"),
                "mimeType": "application/octet-stream",
                "byteSize": 1,
            }))
            .unwrap(),
            channel: crate::pins::PinnedChannel {
                author_handle: String::new(),
                channel_id: crate::pins::LIBRARY_CHANNEL_ID.into(),
                name: crate::pins::LIBRARY_CHANNEL_NAME.into(),
            },
            object_id: object.into(),
            attachment_object_ids: Vec::new(),
            origin,
            pinned_at: NOW.into(),
        }
    }

    /// The directory pass's pin reconciler, which owns every `pin` endorsement: what the
    /// pending loop leaves for it to say.
    async fn directory_pass(me: &Identity) {
        crate::pins::reconcile_endorsements(&me.doc, &me.blobs, me.author_id, &me.app_key, NOW)
            .await;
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
        directory_pass(&s.me).await;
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
        directory_pass(&s.me).await;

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
                &crate::api::call_staged(&self.gestures(), Some(staging), None, &request, NOW)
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
    async fn the_pending_read_says_whether_a_publish_is_uploaded_and_shows_its_files_not_its_item()
    {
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
        assert!(before.get("attachments").is_none(), "{before}");
        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .failed,
            1
        );
        let after = read().await;
        assert_eq!(after["uploaded"], true, "{after}");
        assert!(after.get("item").is_none(), "{after}");
        assert_eq!(after["attachments"][0]["objectID"], "up0-0", "{after}");
        assert_eq!(after["attachments"][0]["filename"], "a.png", "{after}");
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

    #[tokio::test]
    async fn an_upload_reports_how_far_it_has_got_and_nothing_once_it_ends() {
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
        assert_eq!(
            pass_with(&s.ctx_with(&holder), &mut HashMap::new(), 0)
                .await
                .finished,
            1
        );
        // Two objects, the photo and the words, in one slab: thirty shards expected.
        let seen = s.publisher.state.lock().unwrap().seen_progress.clone();
        assert_eq!(seen, [r#"{"p1":[1,30]}"#, r#"{"p1":[2,30]}"#]);
        assert_eq!(s.progress.json(), "{}");

        // Ended by a failure too.
        s.publisher.state.lock().unwrap().failing_uploads = 1;
        s.accept_work("p2", publish(&[s.main], "again", vec![], None))
            .await;
        assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
        assert_eq!(s.progress.json(), "{}");
    }

    mod comment {
        use super::*;

        const SAID_AT: &str = "2026-11-20T10:00:00.000Z";

        fn on(channel_id: &str, reply: Option<(&str, &str)>) -> CommentOn {
            CommentOn {
                channel_id: channel_id.into(),
                published_at: POST_AT.into(),
                comment: reply.map(|(actor, at)| CommentAddress {
                    actor: actor.into(),
                    created_at: at.into(),
                }),
            }
        }

        fn say(on: CommentOn, body: &str, files: Vec<PostFile>, device: Option<&str>) -> Work {
            Work::Comment {
                on,
                version: "hash-of-what-was-shown".into(),
                body: body.into(),
                facets: Vec::new(),
                files,
                created_at: SAID_AT.into(),
                device: device.map(str::to_string),
                upload: None,
            }
        }

        impl Scene {
            fn rkey_of(&self, on: &CommentOn) -> String {
                pin_derive::comment_rkey(
                    &on.target().subject(),
                    &pin_crypto::comment_subject(&crate::own_did(&self.me.app_key), SAID_AT),
                )
            }

            async fn held_in(&self, collection: &str, rkey: &str) -> Option<serde_json::Value> {
                read_record(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    collection,
                    rkey,
                )
                .await
                .unwrap()
                .map(|raw| serde_json::from_slice(&raw).unwrap())
            }
        }

        #[tokio::test]
        async fn a_comment_on_a_public_post_uploads_its_words_then_writes_its_record() {
            let s = Scene::new().await;
            let on = on(&s.main_id(), None);
            s.accept_work("k1", say(on.clone(), "worth saying", vec![], None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.uploads(), vec![vec![b"worth saying".to_vec()]]);
            let rkey = s.rkey_of(&on);
            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &rkey)
                .await
                .expect("the record is written");
            assert_eq!(record["body"], "worth saying");
            assert_eq!(record["createdAt"], SAID_AT);
            assert_eq!(record["version"], "hash-of-what-was-shown");
            assert_eq!(record["bodyURL"], "sia://up0-0");
            let me = crate::own_did(&s.me.app_key);
            assert_eq!(
                record["ref"]["didDht"],
                me.as_str(),
                "a public post is named"
            );
            assert_eq!(record["post"]["didDht"], me.as_str());
            assert!(
                s.held_in(pin_derive::COMMENT_SEAL_COLLECTION, &rkey)
                    .await
                    .is_none(),
                "nothing to seal on a public channel"
            );
            assert_eq!(
                s.held_in(pin_derive::COMMENT_OBJECT_COLLECTION, &rkey)
                    .await
                    .unwrap()["id"],
                "up0-0"
            );
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_comment_on_a_channel_known_of_nothing_is_sealed_and_names_nobody() {
            let s = Scene::new().await;
            let on = on("a-channel-never-seen", None);
            s.accept_work("k1", say(on.clone(), "unsure", vec![], None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            let rkey = s.rkey_of(&on);
            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &rkey)
                .await
                .unwrap();
            assert!(record.get("ref").is_none(), "{record}");
            assert!(record.get("post").is_none(), "{record}");
            assert_eq!(
                s.held_in(pin_derive::COMMENT_SEAL_COLLECTION, &rkey)
                    .await
                    .unwrap()["channelID"],
                "a-channel-never-seen"
            );
        }

        #[tokio::test]
        async fn a_channel_only_visited_answers_from_what_the_visit_recorded() {
            let s = Scene::new().await;
            write_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::SIGHTING_COLLECTION,
                &pin_derive::sighting_channel_rkey("their-channel"),
                serde_json::to_vec(&serde_json::json!({
                    "channelKey": "k",
                    "name": "Theirs",
                    "author": "did:dht:them",
                    "visibility": "public",
                    "comments": true,
                }))
                .unwrap(),
            )
            .await
            .unwrap();
            let on = on("their-channel", None);
            s.accept_work("k1", say(on.clone(), "nice", vec![], None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            let rkey = s.rkey_of(&on);
            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &rkey)
                .await
                .unwrap();
            assert_eq!(record["ref"]["didDht"], "did:dht:them", "{record}");
            assert_eq!(record["post"]["didDht"], "did:dht:them");
            assert!(s
                .held_in(pin_derive::COMMENT_SEAL_COLLECTION, &rkey)
                .await
                .is_none());
        }

        #[tokio::test]
        async fn withdrawing_takes_the_record_and_its_seal_and_leaves_the_files_mark() {
            let s = Scene::new().await;
            let staging = Arc::new(Staging::memory());
            let photo = staged(&staging, b"a photo").await;
            let on = on("a-channel-never-seen", None);
            s.accept_work(
                "k1",
                say(
                    on.clone(),
                    "regretted",
                    vec![staged_file(&photo, "p.png")],
                    Some(staging.device()),
                ),
            )
            .await;
            pass_with(&s.ctx_with(&staging), &mut HashMap::new(), 0).await;
            let rkey = s.rkey_of(&on);
            let id = pin_crypto::comment_subject(&crate::own_did(&s.me.app_key), SAID_AT);

            let answer = s
                .command(
                    "w1",
                    serde_json::json!({
                        "verb": "withdraw-comment",
                        "on": { "channelID": "a-channel-never-seen", "publishedAt": POST_AT },
                        "commentID": id,
                    }),
                )
                .await;
            assert!(answer.get("error").is_none(), "{answer}");
            assert!(s
                .held_in(pin_derive::COMMENT_COLLECTION, &rkey)
                .await
                .is_none());
            assert!(s
                .held_in(pin_derive::COMMENT_SEAL_COLLECTION, &rkey)
                .await
                .is_none());
            assert!(
                s.held_in(pin_derive::COMMENT_FILES_COLLECTION, &rkey)
                    .await
                    .is_some(),
                "what to give back is still known"
            );
        }

        #[tokio::test]
        async fn a_reply_names_its_post_and_carries_no_reference() {
            let s = Scene::new().await;
            let on = on(&s.main_id(), Some(("did:dht:someone", KEPT_AT)));
            s.accept_work("k1", say(on.clone(), "and another thing", vec![], None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &s.rkey_of(&on))
                .await
                .unwrap();
            assert!(record.get("ref").is_none(), "{record}");
            assert_eq!(record["post"]["publishedAt"], POST_AT);
        }

        #[tokio::test]
        async fn its_files_go_up_with_its_words_and_only_the_uploaded_ones_are_named_to_give_back()
        {
            let s = Scene::new().await;
            let staging = Arc::new(Staging::memory());
            let photo = staged(&staging, b"a photo").await;
            let held = pin_manifest::AttachmentRef {
                url: "sia://library".into(),
                mime_type: "audio/mpeg".into(),
                filename: Some("song.mp3".into()),
                byte_size: 9,
                content_hash: Some("hash-song".into()),
                object_id: Some("library".into()),
            };
            let on = on(&s.main_id(), None);
            s.accept_work(
                "k1",
                say(
                    on.clone(),
                    "look",
                    vec![staged_file(&photo, "photo.png"), PostFile::Held(held)],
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
                vec![vec![b"look".to_vec(), b"a photo".to_vec()]],
                "the library item is not uploaded"
            );
            let rkey = s.rkey_of(&on);
            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &rkey)
                .await
                .unwrap();
            let urls: Vec<&str> = record["attachments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["url"].as_str().unwrap())
                .collect();
            assert_eq!(urls, ["sia://up0-1", "sia://library"]);
            assert_eq!(
                s.held_in(pin_derive::COMMENT_FILES_COLLECTION, &rkey)
                    .await
                    .unwrap()["ids"],
                serde_json::json!(["up0-1"])
            );
            assert!(staging.finished().await.unwrap().is_empty(), "released");
        }

        #[tokio::test]
        async fn an_upload_already_recorded_is_not_made_again() {
            let s = Scene::new().await;
            let on = on(&s.main_id(), None);
            let mut pending = Pending {
                work: say(on.clone(), "once", vec![], None),
                at: NOW.into(),
                last_error: None,
                cancelled: false,
            };
            if let Work::Comment { upload, .. } = &mut pending.work {
                *upload = Some(CommentUpload {
                    body_object: Some(("words".into(), "sia://words".into())),
                    attachments: Vec::new(),
                    minted: Vec::new(),
                });
            }
            write_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::PENDING_COLLECTION,
                &pin_derive::pending_rkey("k1"),
                serde_json::to_vec(&pending).unwrap(),
            )
            .await
            .unwrap();
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.uploads().is_empty(), "not uploaded again");
            let record = s
                .held_in(pin_derive::COMMENT_COLLECTION, &s.rkey_of(&on))
                .await
                .unwrap();
            assert_eq!(record["bodyURL"], "sia://words");
        }

        #[tokio::test]
        async fn a_cancel_before_the_record_gives_back_what_the_upload_made() {
            let s = Scene::new().await;
            let on = on(&s.main_id(), None);
            let mut pending = Pending {
                work: say(on.clone(), "never mind", vec![], None),
                at: NOW.into(),
                last_error: None,
                cancelled: true,
            };
            if let Work::Comment { upload, .. } = &mut pending.work {
                *upload = Some(CommentUpload {
                    body_object: Some(("words".into(), "sia://words".into())),
                    attachments: Vec::new(),
                    minted: vec!["photo".into()],
                });
            }
            write_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::PENDING_COLLECTION,
                &pin_derive::pending_rkey("k1"),
                serde_json::to_vec(&pending).unwrap(),
            )
            .await
            .unwrap();
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted(), ["photo", "words"]);
            assert!(s
                .held_in(pin_derive::COMMENT_COLLECTION, &s.rkey_of(&on))
                .await
                .is_none());
        }

        #[tokio::test]
        async fn accepting_mints_its_moment_and_refuses_what_could_never_be_written() {
            let s = Scene::new().await;
            let comment = |body: &str, files: serde_json::Value| {
                serde_json::json!({
                    "verb": "comment",
                    "on": { "channelID": s.main_id(), "publishedAt": POST_AT },
                    "version": "v",
                    "body": body,
                    "files": files,
                })
            };
            let accepted = s.command("c1", comment("hi", serde_json::json!([]))).await;
            assert_eq!(accepted["ok"]["createdAt"], NOW, "{accepted}");
            assert_eq!(s.pending().await.len(), 1);
            let file = serde_json::json!({
                "from": "held", "url": "sia://f", "mimeType": "image/png",
                "byteSize": 1, "contentHash": "h",
            });
            let wordless = s
                .command("c0", comment("", serde_json::json!([file.clone()])))
                .await;
            assert!(wordless.get("error").is_none(), "files alone: {wordless}");
            assert_eq!(s.pending().await.len(), 2);

            // A file picked here and handed to the Curator: held on this device, which the
            // comment then names as the one to upload it.
            let staging = Staging::memory();
            let photo = staged(&staging, b"photo").await;
            let picked = s
                .call(
                    &staging,
                    comment(
                        "",
                        serde_json::json!([{ "from": "staged", "stagedID": photo, "mimeType": "image/png" }]),
                    ),
                )
                .await;
            assert!(picked.get("error").is_none(), "a staged file: {picked}");
            assert_eq!(s.pending().await.len(), 3);

            let empty = s.command("c2", comment("", serde_json::json!([]))).await;
            assert_eq!(empty["error"]["kind"], "invalid", "{empty}");
            let long = s
                .command(
                    "c3",
                    comment(
                        &"x".repeat(pin_engagement::MAX_BODY_BYTES + 1),
                        serde_json::json!([]),
                    ),
                )
                .await;
            assert_eq!(long["error"]["kind"], "invalid", "{long}");
            let many = s
                .command(
                    "c4",
                    comment(
                        "",
                        serde_json::json!(vec![file; pin_engagement::MAX_COMMENT_ATTACHMENTS + 1]),
                    ),
                )
                .await;
            assert_eq!(many["error"]["kind"], "invalid", "{many}");
            assert_eq!(s.pending().await.len(), 3, "nothing refused is held");
        }
    }

    mod remove_file {
        use super::*;

        fn remove(main: &str) -> Work {
            Work::RemoveFile {
                channel_id: main.into(),
                published_at: POST_AT.into(),
                url: "sia://photo".into(),
                removed: None,
            }
        }

        #[tokio::test]
        async fn a_file_comes_out_of_its_post_and_its_bytes_are_freed() {
            let s = Scene::new().await;
            let post = pin_crypto::engagement_subject(&s.main_id(), POST_AT);
            let file = pin_crypto::attachment_subject(&s.main_id(), POST_AT, "hash-photo");
            s.endorse(pin_engagement::KIND_PIN, &post).await;
            s.endorse(pin_engagement::KIND_PIN, &file).await;
            s.endorse(pin_engagement::KIND_LIKE, &file).await;
            s.accept_work("f1", remove(&s.main_id())).await;

            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            directory_pass(&s.me).await;

            let main = s.manifest_of(&s.main).await;
            let edited = main
                .items
                .iter()
                .find(|i| i.published_at == POST_AT)
                .expect("the post stays");
            assert_eq!(edited.id, "body", "its words are the same object");
            assert!(edited.attachments.iter().flatten().next().is_none());
            assert_eq!(edited.edited_at.as_deref(), Some(NOW));
            assert_eq!(main.items.len(), 2, "the other post stays");
            assert!(!s.endorsed(pin_engagement::KIND_PIN, &file).await);
            assert!(!s.endorsed(pin_engagement::KIND_LIKE, &file).await);
            assert!(
                s.endorsed(pin_engagement::KIND_PIN, &post).await,
                "the post's own pin stays"
            );
            assert_eq!(s.deleted(), ["photo"]);
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_file_something_else_holds_is_not_deleted() {
            let s = Scene::new().await;
            s.pin("photo").await;
            s.accept_work("f1", remove(&s.main_id())).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.deleted().is_empty(), "{:?}", s.deleted());
        }

        #[tokio::test]
        async fn a_failed_commit_keeps_what_it_recorded_and_the_retry_frees_it() {
            let s = Scene::new().await;
            s.publisher.state.lock().unwrap().failing_commits = 1;
            s.accept_work("f1", remove(&s.main_id())).await;
            let mut schedule = HashMap::new();

            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            let (_, held) = s.pending().await.remove(0);
            let Work::RemoveFile { removed, .. } = &held.work else {
                panic!("not a remove-file")
            };
            assert_eq!(
                removed.clone().expect("recorded before the commit"),
                Removed {
                    object_ids: vec!["photo".into()],
                    attachments: vec!["hash-photo".into()],
                }
            );
            assert!(s.deleted().is_empty(), "nothing freed before the commit");

            assert_eq!(
                pass(&s, &mut schedule, RETRY_FIRST.as_secs() as i64)
                    .await
                    .finished,
                1
            );
            assert_eq!(s.deleted(), ["photo"]);
        }

        #[tokio::test]
        async fn a_file_already_gone_commits_nothing_and_frees_nothing() {
            let s = Scene::new().await;
            s.accept_work("f1", remove(&s.main_id())).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            s.publisher.state.lock().unwrap().deleted.clear();
            let commits = s.publisher.state.lock().unwrap().commits.len();

            s.accept_work("f2", remove(&s.main_id())).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.publisher.state.lock().unwrap().commits.len(), commits);
            assert!(s.deleted().is_empty());
        }
    }

    mod delete_channel {
        use super::*;

        fn state(id: &str, older: Option<&str>) -> crate::PublishedState {
            crate::PublishedState {
                id: id.into(),
                url: Some(format!("sia://{id}")),
                older_id: older.map(Into::into),
                fp: None,
            }
        }

        impl Scene {
            /// `main` as a channel with an avatar, its own post pinned and the kept one liked,
            /// the kept post's body also pinned in the library, and every kind of publish
            /// state — and a band of `other`'s that must survive.
            async fn furnish_main(&self) {
                let mut m: serde_json::Value = serde_json::from_str(&manifest(
                    serde_json::json!([
                        item("kept", KEPT_AT, None),
                        item("body", POST_AT, Some(("photo", "hash-photo"))),
                    ]),
                    None,
                ))
                .unwrap();
                m["avatar"] = serde_json::json!({
                    "itemURL": "https://sia.example/objects/avatar/shared",
                    "mimeType": "image/png",
                });
                write_manifest(
                    &self.me.doc,
                    self.me.author_id,
                    &self.me.app_key,
                    &self.main,
                    &m.to_string(),
                )
                .await;
                self.endorse(
                    pin_engagement::KIND_PIN,
                    &pin_crypto::engagement_subject(&self.main_id(), POST_AT),
                )
                .await;
                self.endorse(
                    pin_engagement::KIND_LIKE,
                    &pin_crypto::engagement_subject(&self.main_id(), KEPT_AT),
                )
                .await;
                self.pin("kept").await;
                let key = pin_derive::published_key(&self.me.app_key);
                let main = self.main_id();
                let other = pin_crypto::channel_id(&self.other);
                for (rkey, st) in [
                    (
                        pin_derive::published_channel_rkey(&main),
                        state("m2", Some("m1")),
                    ),
                    (
                        pin_derive::published_engagement_rkey(&main),
                        state("t1", None),
                    ),
                    (
                        pin_derive::published_conversation_rkey(&main),
                        state("c1", None),
                    ),
                    (pin_derive::published_members_rkey(&main), state("mt", None)),
                    (
                        pin_derive::published_members_band_rkey(&main, 0, 0),
                        state("b1", None),
                    ),
                    (
                        pin_derive::published_members_band_rkey(&other, 0, 0),
                        state("ob", None),
                    ),
                ] {
                    crate::write_published(&self.me.doc, self.me.author_id, &key, &rkey, &st).await;
                }
            }

            async fn delete_main(&self) -> serde_json::Value {
                let request = serde_json::json!({
                    "id": "d1",
                    "command": { "verb": "delete-channel", "channelID": self.main_id() },
                })
                .to_string();
                serde_json::from_str(&crate::api::call(&self.gestures(), &request, NOW).await)
                    .unwrap()
            }

            fn steps(&self) -> Vec<String> {
                self.publisher.state.lock().unwrap().steps.clone()
            }

            async fn published(&self, rkey: &str) -> bool {
                crate::read_published(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &pin_derive::published_key(&self.me.app_key),
                    rkey,
                )
                .await
                .is_some()
            }
        }

        #[tokio::test]
        async fn a_channel_delete_takes_it_down_and_frees_what_only_it_held() {
            let s = Scene::new().await;
            s.furnish_main().await;
            let main = s.main_id();
            assert_eq!(s.delete_main().await["ok"], serde_json::Value::Null);
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            directory_pass(&s.me).await;

            // Marked before anything is freed.
            let steps = s.steps();
            assert_eq!(steps[0], format!("mark {main}"), "{steps:?}");
            // Everything it alone held: posts, files, its image and every published object.
            // `kept` is pinned in the library, so it stays.
            assert_eq!(
                s.deleted(),
                ["avatar", "b1", "body", "c1", "m1", "m2", "mt", "photo", "t1"]
            );
            assert!(
                !s.endorsed(
                    pin_engagement::KIND_PIN,
                    &pin_crypto::engagement_subject(&main, POST_AT)
                )
                .await
            );
            assert!(
                !s.endorsed(
                    pin_engagement::KIND_LIKE,
                    &pin_crypto::engagement_subject(&main, KEPT_AT)
                )
                .await
            );
            assert!(
                s.manifest_of(&s.other).await.reposts.is_none(),
                "the repost of its post is out of the other channel"
            );
            for rkey in [
                pin_derive::published_channel_rkey(&main),
                pin_derive::published_engagement_rkey(&main),
                pin_derive::published_conversation_rkey(&main),
                pin_derive::published_members_rkey(&main),
                pin_derive::published_members_band_rkey(&main, 0, 0),
            ] {
                assert!(!s.published(&rkey).await, "{rkey} cleared");
            }
            assert!(
                s.published(&pin_derive::published_members_band_rkey(
                    &pin_crypto::channel_id(&s.other),
                    0,
                    0
                ))
                .await,
                "another channel's band is left alone"
            );
            assert!(read_record(
                &s.me.doc,
                &s.me.blobs,
                s.me.author_id,
                crate::own_manifest::OWN_MANIFEST_COLLECTION,
                &main,
            )
            .await
            .unwrap()
            .is_none());
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_channel_whose_mark_fails_frees_nothing_until_it_lands() {
            let s = Scene::new().await;
            s.furnish_main().await;
            s.publisher.state.lock().unwrap().failing_marks = 1;
            s.delete_main().await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            assert!(s.deleted().is_empty());
            let (_, held) = s.pending().await.remove(0);
            let Work::DeleteChannel { removed, .. } = held.work else {
                panic!("a delete-channel record");
            };
            assert_eq!(
                removed.unwrap().object_ids.len(),
                9,
                "recorded before the mark"
            );

            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted().len(), 9);
        }

        #[tokio::test]
        async fn what_a_channel_delete_cannot_free_stays_recorded_alone() {
            let s = Scene::new().await;
            s.furnish_main().await;
            s.publisher
                .state
                .lock()
                .unwrap()
                .failing_deletes
                .insert("photo".into());
            s.delete_main().await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            let (_, held) = s.pending().await.remove(0);
            let Work::DeleteChannel { removed, .. } = held.work else {
                panic!("a delete-channel record");
            };
            assert_eq!(removed.unwrap().object_ids, ["photo"]);

            s.publisher.state.lock().unwrap().failing_deletes.clear();
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.deleted().contains(&"photo".to_string()));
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

    mod edit_post {
        use super::*;

        /// The scene's post's photo, as the post holds it.
        fn photo() -> pin_manifest::AttachmentRef {
            pin_manifest::AttachmentRef {
                url: "sia://photo".into(),
                mime_type: "image/png".into(),
                filename: None,
                byte_size: 64,
                content_hash: Some("hash-photo".into()),
                object_id: Some("photo".into()),
            }
        }

        fn edit(
            s: &Scene,
            published_at: &str,
            body: &str,
            files: Vec<PostFile>,
            device: Option<&str>,
        ) -> Work {
            Work::EditPost {
                channel_id: s.main_id(),
                published_at: published_at.into(),
                body: body.into(),
                facets: None,
                files,
                device: device.map(str::to_string),
                item: None,
                removed: None,
            }
        }

        fn post_subject(s: &Scene) -> String {
            pin_crypto::engagement_subject(&s.main_id(), POST_AT)
        }

        fn photo_subject(s: &Scene) -> String {
            pin_crypto::attachment_subject(&s.main_id(), POST_AT, "hash-photo")
        }

        async fn edited(s: &Scene) -> pin_manifest::ItemRef {
            s.manifest_of(&s.main)
                .await
                .items
                .into_iter()
                .find(|i| i.published_at == POST_AT)
                .expect("the post is still there")
        }

        #[tokio::test]
        async fn an_edit_replaces_the_post_in_place_and_frees_what_it_drops() {
            let s = Scene::new().await;
            s.endorse(pin_engagement::KIND_LIKE, &photo_subject(&s))
                .await;
            s.endorse(pin_engagement::KIND_LIKE, &post_subject(&s))
                .await;
            let staging = Arc::new(Staging::memory());
            let new = staged(&staging, b"new file").await;
            s.accept_work(
                "e1",
                edit(
                    &s,
                    POST_AT,
                    "edited",
                    vec![staged_file(&new, "n.png")],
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
            directory_pass(&s.me).await;

            let manifest = s.manifest_of(&s.main).await;
            let order: Vec<&str> = manifest.items.iter().map(|i| i.id.as_str()).collect();
            assert_eq!(order, ["kept", "up0-1"], "replaced where it stood");
            let item = edited(&s).await;
            assert_eq!(item.summary.as_deref(), Some("edited"));
            assert_eq!(item.edited_at.as_deref(), Some(NOW));
            let files: Vec<_> = item
                .attachments
                .iter()
                .flatten()
                .filter_map(|a| a.object_id.clone())
                .collect();
            assert_eq!(files, ["up0-0"]);
            assert_eq!(s.commits(), [s.main_id()], "only its own channel");
            assert_eq!(
                s.deleted(),
                ["body", "photo"],
                "the old words and the dropped file"
            );
            assert!(
                !s.endorsed(pin_engagement::KIND_LIKE, &photo_subject(&s))
                    .await
            );
            assert!(
                s.endorsed(pin_engagement::KIND_LIKE, &post_subject(&s))
                    .await
            );
            let pin: pin_engagement::Endorsement = serde_json::from_slice(
                &read_record(
                    &s.me.doc,
                    &s.me.blobs,
                    s.me.author_id,
                    pin_derive::ENDORSE_COLLECTION,
                    &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, &post_subject(&s)),
                )
                .await
                .unwrap()
                .expect("the author's own pin"),
            )
            .unwrap();
            assert_eq!(
                Some(pin.version),
                item.content_hash,
                "the own pin stands against the new version"
            );
            assert!(staging.finished().await.unwrap().is_empty(), "released");
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_file_the_edit_keeps_is_neither_freed_nor_unpinned() {
            let s = Scene::new().await;
            s.endorse(pin_engagement::KIND_LIKE, &photo_subject(&s))
                .await;
            s.accept_work(
                "e1",
                edit(&s, POST_AT, "edited", vec![PostFile::Held(photo())], None),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            directory_pass(&s.me).await;

            assert_eq!(
                s.uploads(),
                vec![vec![b"edited".to_vec()]],
                "only the words"
            );
            assert_eq!(edited(&s).await.attachments, Some(vec![photo()]));
            assert_eq!(s.deleted(), ["body"]);
            assert!(
                s.endorsed(pin_engagement::KIND_LIKE, &photo_subject(&s))
                    .await
            );
        }

        #[tokio::test]
        async fn what_a_pin_references_is_not_freed_by_an_edit() {
            let s = Scene::new().await;
            s.pin("photo").await;
            s.accept_work("e1", edit(&s, POST_AT, "edited", vec![], None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted(), ["body"]);
        }

        #[tokio::test]
        async fn a_failed_commit_keeps_the_upload_and_the_retry_does_not_upload_again() {
            let s = Scene::new().await;
            s.publisher.state.lock().unwrap().failing_commits = 1;
            s.accept_work("e1", edit(&s, POST_AT, "edited", vec![], None))
                .await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            let Work::EditPost { item, removed, .. } = &s.pending().await[0].1.work else {
                panic!("not an edit")
            };
            assert!(item.is_some(), "the upload is recorded");
            assert_eq!(
                removed.as_ref().map(|r| r.object_ids.clone()),
                Some(vec!["body".to_string(), "photo".to_string()]),
                "what it frees is recorded before the commit"
            );
            assert!(s.deleted().is_empty(), "nothing freed before the commit");

            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(s.uploads().len(), 1);
            assert_eq!(edited(&s).await.summary.as_deref(), Some("edited"));
            assert_eq!(s.deleted(), ["body", "photo"]);
        }

        #[tokio::test]
        async fn a_landed_edit_is_not_committed_again_when_its_delete_is_retried() {
            let s = Scene::new().await;
            s.publisher.state.lock().unwrap().failing_deletes =
                HashSet::from(["photo".to_string()]);
            s.accept_work("e1", edit(&s, POST_AT, "edited", vec![], None))
                .await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            let Work::EditPost { removed, .. } = &s.pending().await[0].1.work else {
                panic!("not an edit")
            };
            assert_eq!(
                removed.as_ref().map(|r| r.object_ids.clone()),
                Some(vec!["photo".to_string()]),
                "only what failed stays recorded"
            );
            s.publisher.state.lock().unwrap().failing_deletes.clear();
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(s.commits(), [s.main_id()], "committed once");
            assert_eq!(s.uploads().len(), 1);
            assert_eq!(s.deleted(), ["body", "photo"]);
        }

        #[tokio::test]
        async fn an_edit_of_a_post_that_is_gone_uploads_nothing_and_releases_its_files() {
            let s = Scene::new().await;
            let staging = Arc::new(Staging::memory());
            let new = staged(&staging, b"new file").await;
            s.accept_work(
                "e1",
                edit(
                    &s,
                    "2026-01-01T00:00:00.000Z",
                    "edited",
                    vec![staged_file(&new, "n.png")],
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
            assert!(s.uploads().is_empty());
            assert!(s.commits().is_empty());
            assert!(s.deleted().is_empty());
            assert!(staging.finished().await.unwrap().is_empty(), "released");
        }

        #[tokio::test]
        async fn an_edit_cancelled_after_its_upload_gives_it_back_and_keeps_the_old_version() {
            let s = Scene::new().await;
            s.publisher.state.lock().unwrap().failing_commits = 1;
            s.accept_work(
                "e1",
                edit(&s, POST_AT, "edited", vec![PostFile::Held(photo())], None),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            assert_eq!(s.cancel("e1").await["ok"], serde_json::Value::Null);
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(
                s.deleted(),
                ["up0-0"],
                "the new words, never the file it held"
            );
            assert_eq!(edited(&s).await.id, "body", "the old version stays");
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_cancel_after_the_edit_landed_keeps_it() {
            let s = Scene::new().await;
            {
                let mut state = s.publisher.state.lock().unwrap();
                state.cancel_after_commit = Some("e1".into());
                state.failing_deletes = HashSet::from(["body".to_string()]);
            }
            s.accept_work("e1", edit(&s, POST_AT, "edited", vec![], None))
                .await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(edited(&s).await.summary.as_deref(), Some("edited"));
            assert!(
                !s.deleted().contains(&"up0-0".to_string()),
                "the new version is kept"
            );
        }

        #[tokio::test]
        async fn an_edit_is_refused_what_it_cannot_do_and_shows_while_it_uploads() {
            let s = Scene::new().await;
            let staging = Staging::memory();
            let refused = |answer: serde_json::Value, kind: &str| {
                assert_eq!(answer["error"]["kind"], kind, "{answer}");
            };
            refused(
                s.call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-post", "channelID": "nope", "publishedAt": POST_AT, "body": "x",
                    }),
                )
                .await,
                "not-found",
            );
            refused(
                s.call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-post", "channelID": s.main_id(), "publishedAt": POST_AT,
                    }),
                )
                .await,
                "invalid",
            );
            refused(
                s.call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-post", "channelID": s.main_id(), "publishedAt": POST_AT,
                        "files": [{ "from": "staged", "stagedID": "missing", "mimeType": "image/png" }],
                    }),
                )
                .await,
                "not-found",
            );
            let photo = staged(&staging, b"photo").await;
            let answer = s
                .call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-post", "channelID": s.main_id(), "publishedAt": POST_AT,
                        "body": "edited",
                        "files": [{ "from": "staged", "stagedID": photo, "mimeType": "image/png" }],
                    }),
                )
                .await;
            assert!(answer.get("error").is_none(), "{answer}");
            let Work::EditPost { device, .. } = &s.pending().await[0].1.work else {
                panic!("not an edit")
            };
            assert_eq!(device.as_deref(), Some(staging.device()));
            let read: serde_json::Value = serde_json::from_str(
                &crate::api::read(&s.gestures(), r#"{"read":"pending"}"#).await,
            )
            .unwrap();
            assert_eq!(read["ok"][0]["verb"], "edit-post", "{read}");
            assert_eq!(read["ok"][0]["uploaded"], false, "{read}");
            assert!(read["ok"][0].get("removed").is_none(), "{read}");
        }
    }

    /// Somebody else's post, circulated.
    const THEIR_AT: &str = "2026-10-30T00:00:00.000Z";

    fn theirs() -> pin_manifest::PortalAddress {
        pin_manifest::PortalAddress {
            did_dht: "did:dht:someone".into(),
            channel_id: "their-channel".into(),
            published_at: THEIR_AT.into(),
            comment: None,
        }
    }

    impl Scene {
        /// Make a command under `id`, as a client does.
        async fn command(&self, id: &str, command: serde_json::Value) -> serde_json::Value {
            let request = serde_json::json!({ "id": id, "command": command }).to_string();
            serde_json::from_str(
                &crate::api::call_staged(&self.gestures(), None, None, &request, NOW).await,
            )
            .unwrap()
        }

        async fn repost(&self, id: &str, k: &[u8; 32]) -> serde_json::Value {
            self.command(
                id,
                serde_json::json!({
                    "verb": "repost",
                    "channelID": pin_crypto::channel_id(k),
                    "target": theirs(),
                    "cachedName": "Theirs",
                    "contentHash": "their-hash",
                }),
            )
            .await
        }

        async fn unrepost(&self, id: &str, k: &[u8; 32]) -> serde_json::Value {
            self.command(
                id,
                serde_json::json!({
                    "verb": "unrepost",
                    "channelID": pin_crypto::channel_id(k),
                    "target": theirs(),
                }),
            )
            .await
        }

        async fn carries_theirs(&self, k: &[u8; 32]) -> bool {
            carries(&self.manifest_of(k).await, &theirs())
        }

        fn their_subject() -> String {
            pin_crypto::engagement_subject("their-channel", THEIR_AT)
        }

        async fn repost_record(&self) -> Option<serde_json::Value> {
            read_record(
                &self.me.doc,
                &self.me.blobs,
                self.me.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey(pin_engagement::KIND_REPOST, &Self::their_subject()),
            )
            .await
            .unwrap()
            .map(|raw| serde_json::from_slice(&raw).unwrap())
        }
    }

    #[tokio::test]
    async fn a_repost_puts_the_portal_in_and_endorses_the_version_circulated() {
        let s = Scene::new().await;
        assert!(s.repost("r1", &s.main).await.get("ok").is_some());
        assert!(!s.carries_theirs(&s.main).await, "accepted, not yet done");

        let out = pass(&s, &mut HashMap::new(), 0).await;
        assert_eq!(out.finished, 1);
        let main = s.manifest_of(&s.main).await;
        let portal = main.reposts.iter().flatten().next().expect("the portal");
        assert_eq!(portal.address(), theirs());
        assert_eq!(portal.reposted_at, NOW);
        assert_eq!(portal.cached_name.as_deref(), Some("Theirs"));
        let record = s.repost_record().await.expect("the repost endorsement");
        assert_eq!(record["version"], "their-hash");
        assert_eq!(record["ref"]["didDht"], "did:dht:someone");
        let signed: pin_engagement::Endorsement = serde_json::from_value(record).unwrap();
        signed.verify().expect("a record a fold would count");
        assert!(
            s.publisher.state.lock().unwrap().uploads.is_empty(),
            "a portal carries no bytes"
        );
        assert!(s.pending().await.is_empty());
    }

    #[tokio::test]
    async fn a_repost_a_channel_already_carries_commits_nothing() {
        let s = Scene::new().await;
        s.repost("r1", &s.main).await;
        pass(&s, &mut HashMap::new(), 0).await;
        let commits = s.commits().len();
        s.repost("r2", &s.main).await;
        pass(&s, &mut HashMap::new(), 0).await;
        assert_eq!(s.commits().len(), commits);
    }

    #[tokio::test]
    async fn the_endorsement_stands_while_any_channel_carries_the_portal() {
        let s = Scene::new().await;
        s.repost("r1", &s.main).await;
        s.repost("r2", &s.other).await;
        pass(&s, &mut HashMap::new(), 0).await;
        assert!(s.carries_theirs(&s.main).await && s.carries_theirs(&s.other).await);

        s.unrepost("u1", &s.main).await;
        pass(&s, &mut HashMap::new(), 0).await;
        assert!(!s.carries_theirs(&s.main).await);
        assert!(
            s.repost_record().await.is_some(),
            "another channel still carries it"
        );

        s.unrepost("u2", &s.other).await;
        pass(&s, &mut HashMap::new(), 0).await;
        assert!(!s.carries_theirs(&s.other).await);
        assert!(s.repost_record().await.is_none(), "withdrawn with the last");
    }

    #[tokio::test]
    async fn an_unrepost_withdraws_nothing_while_a_channel_will_not_open() {
        let s = Scene::new().await;
        s.repost("r1", &s.main).await;
        s.repost("r2", &s.other).await;
        pass(&s, &mut HashMap::new(), 0).await;
        // `other` carries it, and its manifest will not read.
        write_record(
            &s.me.doc,
            s.me.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &pin_crypto::channel_id(&s.other),
            b"not a sealed manifest".to_vec(),
        )
        .await
        .unwrap();

        s.unrepost("u1", &s.main).await;
        let out = pass(&s, &mut HashMap::new(), 0).await;
        assert_eq!(out.failed, 1);
        assert!(s.repost_record().await.is_some());
    }

    #[tokio::test]
    async fn the_last_press_replaces_one_still_pending() {
        let s = Scene::new().await;
        s.repost("r1", &s.main).await;
        s.unrepost("u1", &s.main).await;
        let pending = s.pending().await;
        assert_eq!(
            pending
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["u1"],
            "the repost is replaced"
        );
        // Another channel's is not.
        s.repost("r2", &s.other).await;
        assert_eq!(s.pending().await.len(), 2);

        pass(&s, &mut HashMap::new(), 0).await;
        assert!(!s.carries_theirs(&s.main).await);
        assert!(s.carries_theirs(&s.other).await);
    }

    #[tokio::test]
    async fn a_repost_is_refused_into_a_channel_not_this_identitys_and_cannot_be_cancelled() {
        let s = Scene::new().await;
        let stranger = pin_derive::hkdf32(&s.me.app_key, b"pin:testnet-stranger:v1");
        let refused = s.repost("r1", &stranger).await;
        assert_eq!(refused["error"]["kind"], "not-found", "{refused}");
        assert!(s.pending().await.is_empty());

        s.repost("r2", &s.main).await;
        let cancel = s
            .command(
                "c1",
                serde_json::json!({ "verb": "cancel", "commandID": "r2" }),
            )
            .await;
        assert_eq!(cancel["error"]["kind"], "invalid", "{cancel}");
    }

    #[tokio::test]
    async fn a_file_removal_is_refused_from_a_channel_not_this_identitys_and_cannot_be_cancelled() {
        let s = Scene::new().await;
        let remove = |k: &[u8; 32]| {
            serde_json::json!({
                "verb": "remove-file",
                "channelID": pin_crypto::channel_id(k),
                "publishedAt": POST_AT,
                "url": "sia://photo",
            })
        };
        let stranger = pin_derive::hkdf32(&s.me.app_key, b"pin:testnet-stranger:v1");
        let refused = s.command("f1", remove(&stranger)).await;
        assert_eq!(refused["error"]["kind"], "not-found", "{refused}");
        assert!(s.pending().await.is_empty());

        let accepted = s.command("f2", remove(&s.main)).await;
        assert!(accepted.get("error").is_none(), "{accepted}");
        let cancel = s
            .command(
                "c1",
                serde_json::json!({ "verb": "cancel", "commandID": "f2" }),
            )
            .await;
        assert_eq!(cancel["error"]["kind"], "invalid", "{cancel}");
        assert_eq!(s.pending().await.len(), 1);
    }

    mod profile_images {
        use super::*;

        const OLD_AVATAR: &str = "sia://host/objects/old-avatar/shared#encryption_key=a";
        const OLD_COVER: &str = "sia://host/objects/old-cover/shared#encryption_key=c";
        const EARLIER: &str = "2026-11-01T00:00:00.000Z";
        const LATER: &str = "2026-11-03T00:00:00.000Z";

        fn save(
            avatar: Option<ImageChange>,
            cover: Option<ImageChange>,
            saved_at: &str,
            device: Option<&str>,
        ) -> Work {
            Work::SetProfileImages {
                avatar,
                cover,
                saved_at: saved_at.into(),
                device: device.map(str::to_string),
                upload: None,
                removed: None,
            }
        }

        fn uploaded(mut work: Work, avatar: (&str, &str)) -> Work {
            if let Work::SetProfileImages { upload, .. } = &mut work {
                *upload = Some(ProfileUpload {
                    avatar: Some((avatar.0.into(), avatar.1.into())),
                    cover: None,
                });
            }
            work
        }

        impl Scene {
            /// A profile with both images set.
            async fn with_profile(&self, profile: serde_json::Value) {
                self.me
                    .set_settings(serde_json::json!({ "myChannels": [], "profile": profile }))
                    .await;
            }

            async fn with_both_images(&self) {
                self.with_profile(serde_json::json!({
                    "username": "me",
                    "avatarURL": OLD_AVATAR,
                    "coverURL": OLD_COVER,
                    "updatedAt": EARLIER,
                }))
                .await;
            }

            async fn profile(&self) -> crate::settings::ProfileRecord {
                read_profile(&self.ctx()).await.unwrap()
            }

            async fn save_call(
                &self,
                staging: &Staging,
                command: serde_json::Value,
            ) -> serde_json::Value {
                let request = serde_json::json!({ "id": "i1", "command": command }).to_string();
                serde_json::from_str(
                    &crate::api::call_staged(&self.gestures(), Some(staging), None, &request, NOW)
                        .await,
                )
                .unwrap()
            }
        }

        #[tokio::test]
        async fn a_new_avatar_is_uploaded_named_and_the_old_one_freed() {
            let s = Scene::new().await;
            s.with_both_images().await;
            let staging = Arc::new(Staging::memory());
            let picked = staged(&staging, b"a face").await;
            s.accept_work(
                "i1",
                save(
                    Some(ImageChange::Set(picked)),
                    None,
                    NOW,
                    Some(staging.device()),
                ),
            )
            .await;
            let ctx = s.ctx_with(&staging);
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.uploads(), vec![vec![b"a face".to_vec()]]);
            let profile = s.profile().await;
            assert_eq!(profile.avatar_url.as_deref(), Some("sia://up0-0"));
            assert_eq!(profile.avatar_at.as_deref(), Some(NOW));
            assert_eq!(
                profile.cover_url.as_deref(),
                Some(OLD_COVER),
                "the cover is untouched"
            );
            assert_eq!(profile.cover_at, None);
            assert_eq!(profile.username.as_deref(), Some("me"), "the text is kept");
            assert_eq!(s.deleted(), ["old-avatar"]);
            assert!(staging.finished().await.unwrap().is_empty(), "released");
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_removed_cover_uploads_nothing_and_frees_the_old_one() {
            let s = Scene::new().await;
            s.with_both_images().await;
            s.accept_work("i1", save(None, Some(ImageChange::Remove), NOW, None))
                .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert!(s.uploads().is_empty());
            let profile = s.profile().await;
            assert_eq!(profile.cover_url, None);
            assert_eq!(profile.cover_at.as_deref(), Some(NOW));
            assert_eq!(profile.avatar_url.as_deref(), Some(OLD_AVATAR));
            assert_eq!(s.deleted(), ["old-cover"]);
        }

        #[tokio::test]
        async fn a_save_that_runs_after_a_newer_one_leaves_its_image_alone() {
            let s = Scene::new().await;
            s.with_both_images().await;
            let staging = Arc::new(Staging::memory());
            let older = staged(&staging, b"older face").await;
            let newer = staged(&staging, b"newer face").await;
            let ctx = s.ctx_with(&staging);
            s.accept_work(
                "newer",
                save(
                    Some(ImageChange::Set(newer)),
                    None,
                    LATER,
                    Some(staging.device()),
                ),
            )
            .await;
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);
            s.accept_work(
                "older",
                save(
                    Some(ImageChange::Set(older)),
                    Some(ImageChange::Remove),
                    EARLIER,
                    Some(staging.device()),
                ),
            )
            .await;
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            let profile = s.profile().await;
            assert_eq!(
                profile.avatar_url.as_deref(),
                Some("sia://up0-0"),
                "the newer image stays"
            );
            assert_eq!(profile.avatar_at.as_deref(), Some(LATER));
            assert_eq!(
                profile.cover_url, None,
                "the cover no newer save touched is cleared"
            );
            assert_eq!(
                s.uploads().len(),
                1,
                "an image a newer save set is not uploaded"
            );
            assert_eq!(s.deleted(), ["old-avatar", "old-cover"]);
            assert!(
                staging.finished().await.unwrap().is_empty(),
                "both released"
            );
        }

        #[tokio::test]
        async fn an_upload_made_before_a_newer_save_landed_is_given_back() {
            let s = Scene::new().await;
            s.with_profile(serde_json::json!({
                "avatarURL": "sia://newest",
                "avatarAt": LATER,
                "updatedAt": LATER,
            }))
            .await;
            s.accept_work(
                "i1",
                uploaded(
                    save(Some(ImageChange::Set("gone".into())), None, EARLIER, None),
                    ("late-face", "sia://late-face"),
                ),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(
                s.profile().await.avatar_url.as_deref(),
                Some("sia://newest")
            );
            assert_eq!(s.deleted(), ["late-face"]);
        }

        #[tokio::test]
        async fn a_replaced_image_that_will_not_delete_stays_recorded_and_is_freed_on_a_retry() {
            let s = Scene::new().await;
            s.with_both_images().await;
            s.publisher
                .state
                .lock()
                .unwrap()
                .failing_deletes
                .insert("old-cover".into());
            s.accept_work("i1", save(None, Some(ImageChange::Remove), NOW, None))
                .await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            assert_eq!(
                s.profile().await.cover_url,
                None,
                "the profile is written first"
            );
            let Work::SetProfileImages { removed, .. } = &s.pending().await[0].1.work else {
                panic!("not a profile image save")
            };
            assert_eq!(removed.as_deref(), Some(&["old-cover".to_string()][..]));

            s.publisher.state.lock().unwrap().failing_deletes.clear();
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(s.deleted(), ["old-cover"]);
        }

        #[tokio::test]
        async fn images_on_another_device_wait_for_it() {
            let s = Scene::new().await;
            s.with_both_images().await;
            let holder = Arc::new(Staging::memory());
            let picked = staged(&holder, b"a face").await;
            s.accept_work(
                "i1",
                save(
                    Some(ImageChange::Set(picked)),
                    None,
                    NOW,
                    Some(holder.device()),
                ),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            assert_eq!(
                s.pending().await[0].1.last_error.as_deref(),
                Some(WAITING_ON_DEVICE)
            );
            assert_eq!(s.profile().await.avatar_url.as_deref(), Some(OLD_AVATAR));
        }

        #[tokio::test]
        async fn a_save_cancelled_after_its_upload_gives_it_back_and_keeps_the_old_images() {
            let s = Scene::new().await;
            s.with_both_images().await;
            s.accept_work(
                "i1",
                uploaded(
                    save(Some(ImageChange::Set("x".into())), None, NOW, None),
                    ("made", "sia://made"),
                ),
            )
            .await;
            assert!(s.cancel("i1").await.get("error").is_none());
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.profile().await.avatar_url.as_deref(), Some(OLD_AVATAR));
            assert_eq!(s.deleted(), ["made"]);
        }

        #[tokio::test]
        async fn a_save_is_refused_what_it_cannot_do_and_accepted_with_its_moment() {
            let s = Scene::new().await;
            s.with_both_images().await;
            let staging = Staging::memory();
            let picked = staged(&staging, b"a face").await;

            let empty = s
                .save_call(
                    &staging,
                    serde_json::json!({ "verb": "set-profile-images" }),
                )
                .await;
            assert_eq!(empty["error"]["kind"], "invalid", "{empty}");
            let missing = s
                .save_call(
                    &staging,
                    serde_json::json!({ "verb": "set-profile-images", "avatar": { "set": "nope" } }),
                )
                .await;
            assert_eq!(missing["error"]["kind"], "not-found", "{missing}");
            assert!(s.pending().await.is_empty());

            let accepted = s
                .save_call(
                    &staging,
                    serde_json::json!({
                        "verb": "set-profile-images",
                        "avatar": { "set": picked },
                        "cover": "remove",
                    }),
                )
                .await;
            assert!(accepted.get("error").is_none(), "{accepted}");
            assert_eq!(
                s.pending().await[0].1.work,
                save(
                    Some(ImageChange::Set(picked)),
                    Some(ImageChange::Remove),
                    NOW,
                    Some(staging.device())
                )
            );
        }
    }

    mod create_channel {
        use super::*;

        fn creating(
            app_key: &[u8; 32],
            name: &str,
            visibility: &str,
            avatar: Option<&str>,
            cover: Option<&str>,
            device: Option<&str>,
        ) -> Work {
            let pick = |id: Option<&str>| {
                id.map(|staged_id| ImagePick {
                    staged_id: staged_id.into(),
                    mime_type: "image/png".into(),
                })
            };
            Work::CreateChannel {
                channel_id: pin_crypto::channel_id(&pin_derive::created_channel_key(app_key, "c1")),
                name: name.into(),
                description: "a description".into(),
                visibility: visibility.into(),
                show_on_profile: true,
                avatar: pick(avatar),
                cover: pick(cover),
                created_at: NOW.into(),
                device: device.map(str::to_string),
                upload: None,
                committed: false,
            }
        }

        impl Scene {
            fn created_key(&self) -> [u8; 32] {
                pin_derive::created_channel_key(&self.me.app_key, "c1")
            }

            async fn owned(&self) -> Vec<crate::settings::OwnChannel> {
                crate::settings::read(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &self.me.app_key,
                )
                .await
                .unwrap()
                .unwrap()
                .own_channels
            }

            async fn create_call(
                &self,
                staging: &Staging,
                command: serde_json::Value,
            ) -> serde_json::Value {
                let request = serde_json::json!({ "id": "c1", "command": command }).to_string();
                serde_json::from_str(
                    &crate::api::call_staged(&self.gestures(), Some(staging), None, &request, NOW)
                        .await,
                )
                .unwrap()
            }
        }

        #[tokio::test]
        async fn a_channel_is_committed_with_its_images_then_recorded_as_owned() {
            let s = Scene::new().await;
            let staging = Arc::new(Staging::memory());
            let avatar = staged(&staging, b"a face").await;
            let cover = staged(&staging, b"a view").await;
            s.accept_work(
                "c1",
                creating(
                    &s.me.app_key,
                    "Mine",
                    "public",
                    Some(&avatar),
                    Some(&cover),
                    Some(staging.device()),
                ),
            )
            .await;
            let ctx = s.ctx_with(&staging);
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            let k = s.created_key();
            let id = pin_crypto::channel_id(&k);
            assert_eq!(
                s.uploads(),
                vec![vec![b"a face".to_vec(), b"a view".to_vec()]]
            );
            assert_eq!(s.commits(), [id.clone()]);
            let manifest = s.manifest_of(&k).await;
            assert_eq!(manifest.name, "Mine");
            assert_eq!(manifest.description, "a description");
            assert_eq!(manifest.published_at, NOW);
            assert_eq!(
                manifest.visibility,
                Some(pin_manifest::ChannelVisibility::Public)
            );
            assert_eq!(
                manifest.author_did_dht.as_deref(),
                Some(crate::own_did(&s.me.app_key).as_str())
            );
            assert_eq!(manifest.author_pubkey, pin_sia::public_key(&s.me.app_key));
            let avatar = manifest.avatar.expect("an avatar");
            assert_eq!(avatar.item_url, "sia://up0-0");
            assert_eq!(avatar.mime_type, "image/png");
            assert_eq!(avatar.byte_size, Some(6));
            assert_eq!(
                avatar.content_hash.as_deref(),
                Some(pin_crypto::content_hash(b"a face").as_str())
            );
            assert_eq!(manifest.cover.expect("a cover").item_url, "sia://up0-1");

            let owned = s.owned().await;
            let mine = owned
                .iter()
                .find(|c| c.channel_id == id)
                .expect("recorded as owned");
            assert_eq!(mine.record.name, "Mine");
            assert_eq!(mine.record.created_at, NOW);
            assert_eq!(
                pin_crypto::channel_key_from_base64(&mine.record.channel_key),
                Some(k)
            );
            let settings =
                crate::settings::read(&s.me.doc, &s.me.blobs, s.me.author_id, &s.me.app_key)
                    .await
                    .unwrap()
                    .unwrap();
            assert!(
                settings.watches.iter().any(|w| w.channel_id == id),
                "watched"
            );
            assert!(
                settings
                    .followed_channels
                    .iter()
                    .any(|f| f.channel_id == id),
                "followed"
            );
            assert!(staging.finished().await.unwrap().is_empty(), "released");
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_secret_channel_is_owned_and_watched_and_not_followed() {
            let s = Scene::new().await;
            s.accept_work(
                "c1",
                creating(&s.me.app_key, "Hidden", "secret", None, None, None),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            let id = pin_crypto::channel_id(&s.created_key());
            assert!(s.uploads().is_empty());
            assert_eq!(s.commits(), [id.clone()]);
            let settings =
                crate::settings::read(&s.me.doc, &s.me.blobs, s.me.author_id, &s.me.app_key)
                    .await
                    .unwrap()
                    .unwrap();
            assert!(settings.own_channels.iter().any(|c| c.channel_id == id));
            assert!(settings.watches.iter().any(|w| w.channel_id == id));
            assert!(!settings
                .followed_channels
                .iter()
                .any(|f| f.channel_id == id));
        }

        #[tokio::test]
        async fn a_manifest_already_committed_is_not_committed_again() {
            // A crash between the commit and recording it runs the step again.
            let s = Scene::new().await;
            let k = s.created_key();
            write_manifest(
                &s.me.doc,
                s.me.author_id,
                &s.me.app_key,
                &k,
                &serde_json::to_string(&pin_manifest::create_channel(
                    pin_manifest::NewChannel {
                        name: "Mine".into(),
                        description: String::new(),
                        comments: None,
                        visibility: None,
                        author_pubkey: "ed25519:aa".into(),
                        author_did_dht: None,
                        avatar: None,
                        cover: None,
                    },
                    NOW,
                ))
                .unwrap(),
            )
            .await;
            s.accept_work(
                "c1",
                creating(&s.me.app_key, "Mine", "public", None, None, None),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert!(s.commits().is_empty());
            let id = pin_crypto::channel_id(&k);
            assert!(s.owned().await.iter().any(|c| c.channel_id == id));
        }

        #[tokio::test]
        async fn images_on_another_device_wait_for_it_and_nothing_is_committed() {
            let s = Scene::new().await;
            let holder = Arc::new(Staging::memory());
            let picked = staged(&holder, b"a face").await;
            s.accept_work(
                "c1",
                creating(
                    &s.me.app_key,
                    "Mine",
                    "public",
                    Some(&picked),
                    None,
                    Some(holder.device()),
                ),
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.failed, 1);
            assert_eq!(
                s.pending().await[0].1.last_error.as_deref(),
                Some(WAITING_ON_DEVICE)
            );
            assert!(s.commits().is_empty());
            let id = pin_crypto::channel_id(&s.created_key());
            assert!(!s.owned().await.iter().any(|c| c.channel_id == id));
        }

        #[tokio::test]
        async fn a_create_cancelled_before_its_commit_gives_back_its_upload_and_records_nothing() {
            let s = Scene::new().await;
            let mut work = creating(&s.me.app_key, "Mine", "public", Some("x"), None, None);
            if let Work::CreateChannel { upload, .. } = &mut work {
                *upload = Some(ChannelUpload {
                    avatar: Some(pin_manifest::ChannelImage {
                        item_url: "sia://made".into(),
                        mime_type: "image/png".into(),
                        content_hash: None,
                        byte_size: None,
                    }),
                    cover: None,
                    objects: vec!["made".into()],
                });
            }
            s.accept_work("c1", work).await;
            assert!(s.cancel("c1").await.get("error").is_none());
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.deleted(), ["made"]);
            assert!(s.commits().is_empty());
            let id = pin_crypto::channel_id(&s.created_key());
            assert!(!s.owned().await.iter().any(|c| c.channel_id == id));
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_cancel_landing_during_the_upload_stops_the_commit_and_gives_the_upload_back() {
            let s = Scene::new().await;
            let staging = Arc::new(Staging::memory());
            let picked = staged(&staging, b"a face").await;
            s.accept_work(
                "c1",
                creating(
                    &s.me.app_key,
                    "Mine",
                    "public",
                    Some(&picked),
                    None,
                    Some(staging.device()),
                ),
            )
            .await;
            s.publisher.state.lock().unwrap().cancel_after_upload = Some("c1".into());
            let ctx = s.ctx_with(&staging);
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            assert!(s.commits().is_empty());
            assert_eq!(s.deleted(), ["up0-0"]);
            let id = pin_crypto::channel_id(&s.created_key());
            assert!(!s.owned().await.iter().any(|c| c.channel_id == id));
            assert!(staging.finished().await.unwrap().is_empty(), "released");
        }

        #[tokio::test]
        async fn a_cancel_is_refused_once_committed_and_one_landing_during_the_commit_is_too_late()
        {
            let s = Scene::new().await;
            s.accept_work(
                "c1",
                creating(&s.me.app_key, "Mine", "public", None, None, None),
            )
            .await;
            s.publisher.state.lock().unwrap().cancel_after_commit = Some("c1".into());
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            let id = pin_crypto::channel_id(&s.created_key());
            assert!(
                s.owned().await.iter().any(|c| c.channel_id == id),
                "the published channel is recorded"
            );

            let mut committed = creating(&s.me.app_key, "Again", "public", None, None, None);
            if let Work::CreateChannel {
                committed: slot, ..
            } = &mut committed
            {
                *slot = true;
            }
            s.accept_work("c1", committed).await;
            assert_eq!(s.cancel("c1").await["error"]["kind"], "invalid");
        }

        #[tokio::test]
        async fn a_create_is_refused_what_it_cannot_do_and_names_its_channel_at_once() {
            let s = Scene::new().await;
            let staging = Staging::memory();
            let picked = staged(&staging, b"a face").await;
            let base = |over: serde_json::Value| {
                let mut c = serde_json::json!({
                    "verb": "create-channel",
                    "name": "Mine",
                    "visibility": "public",
                    "showOnProfile": true,
                });
                for (k, v) in over.as_object().unwrap() {
                    c[k] = v.clone();
                }
                c
            };

            let unnamed = s
                .create_call(&staging, base(serde_json::json!({ "name": "  " })))
                .await;
            assert_eq!(unnamed["error"]["kind"], "invalid", "{unnamed}");
            let open = s
                .create_call(&staging, base(serde_json::json!({ "visibility": "open" })))
                .await;
            assert_eq!(open["error"]["kind"], "invalid", "{open}");
            let missing = s
                .create_call(
                    &staging,
                    base(serde_json::json!({ "avatar": { "stagedID": "nope", "mimeType": "image/png" } })),
                )
                .await;
            assert_eq!(missing["error"]["kind"], "not-found", "{missing}");
            assert!(s.pending().await.is_empty());

            let command = base(serde_json::json!({
                "description": " a description ",
                "avatar": { "stagedID": picked, "mimeType": "image/png" },
            }));
            let accepted = s.create_call(&staging, command.clone()).await;
            let id = pin_crypto::channel_id(&s.created_key());
            assert_eq!(accepted["ok"]["channelID"], id.as_str(), "{accepted}");
            assert_eq!(
                s.pending().await[0].1.work,
                creating(
                    &s.me.app_key,
                    "Mine",
                    "public",
                    Some(&picked),
                    None,
                    Some(staging.device())
                )
            );
            let again = s.create_call(&staging, command).await;
            assert_eq!(
                again["ok"]["channelID"],
                id.as_str(),
                "a resend names the same channel"
            );
            assert_eq!(s.pending().await.len(), 1);
        }
    }

    mod edit_channel {
        use super::*;

        const OLD_AVATAR: &str = "sia://host/objects/old-avatar/shared#encryption_key=a";
        const OLD_COVER: &str = "sia://host/objects/old-cover/shared#encryption_key=c";

        fn editing(channel_id: String) -> Work {
            Work::EditChannel {
                channel_id,
                name: None,
                description: None,
                comments: None,
                avatar: None,
                cover: None,
                device: None,
                upload: None,
                removed: None,
                committed: false,
            }
        }

        fn set(staged_id: &str) -> Option<ChannelImageChange> {
            Some(ChannelImageChange::Set(ImagePick {
                staged_id: staged_id.into(),
                mime_type: "image/png".into(),
            }))
        }

        impl Scene {
            /// The main channel, with both images set.
            async fn with_images(&self) {
                let mut m: serde_json::Value = serde_json::from_str(&manifest(
                    serde_json::json!([
                        item("kept", KEPT_AT, None),
                        item("body", POST_AT, Some(("photo", "hash-photo"))),
                    ]),
                    None,
                ))
                .unwrap();
                m["avatar"] = serde_json::json!({ "itemURL": OLD_AVATAR, "mimeType": "image/png" });
                m["cover"] = serde_json::json!({ "itemURL": OLD_COVER, "mimeType": "image/png" });
                write_manifest(
                    &self.me.doc,
                    self.me.author_id,
                    &self.me.app_key,
                    &self.main,
                    &m.to_string(),
                )
                .await;
            }

            async fn main_name(&self) -> String {
                crate::settings::read(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &self.me.app_key,
                )
                .await
                .unwrap()
                .unwrap()
                .own_channels
                .into_iter()
                .find(|c| c.channel_id == self.main_id())
                .unwrap()
                .record
                .name
            }

            async fn edit_call(
                &self,
                staging: &Staging,
                command: serde_json::Value,
            ) -> serde_json::Value {
                let request = serde_json::json!({ "id": "e1", "command": command }).to_string();
                serde_json::from_str(
                    &crate::api::call_staged(&self.gestures(), Some(staging), None, &request, NOW)
                        .await,
                )
                .unwrap()
            }
        }

        #[tokio::test]
        async fn a_new_avatar_and_name_are_committed_and_the_old_avatar_freed() {
            let s = Scene::new().await;
            s.with_images().await;
            let staging = Arc::new(Staging::memory());
            let picked = staged(&staging, b"a face").await;
            let mut work = editing(s.main_id());
            if let Work::EditChannel {
                name,
                avatar,
                device,
                ..
            } = &mut work
            {
                *name = Some("Renamed".into());
                *avatar = set(&picked);
                *device = Some(staging.device().into());
            }
            s.accept_work("e1", work).await;
            let ctx = s.ctx_with(&staging);
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.uploads(), vec![vec![b"a face".to_vec()]]);
            assert_eq!(s.commits(), [s.main_id()]);
            let m = s.manifest_of(&s.main).await;
            assert_eq!(m.name, "Renamed");
            assert_eq!(m.avatar.unwrap().item_url, "sia://up0-0");
            assert_eq!(
                m.cover.unwrap().item_url,
                OLD_COVER,
                "the cover is untouched"
            );
            assert_eq!(m.items.len(), 2, "the posts are kept");
            assert_eq!(s.main_name().await, "Renamed");
            assert_eq!(s.deleted(), ["old-avatar"]);
            assert!(staging.finished().await.unwrap().is_empty(), "released");
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_removed_cover_and_comments_turned_off_upload_nothing_and_free_the_cover() {
            let s = Scene::new().await;
            s.with_images().await;
            let mut work = editing(s.main_id());
            if let Work::EditChannel {
                cover, comments, ..
            } = &mut work
            {
                *cover = Some(ChannelImageChange::Remove);
                *comments = Some(false);
            }
            s.accept_work("e1", work).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert!(s.uploads().is_empty());
            let m = s.manifest_of(&s.main).await;
            assert_eq!(m.cover, None);
            assert_eq!(m.avatar.unwrap().item_url, OLD_AVATAR);
            assert_eq!(m.comments, Some(false));
            assert_eq!(m.name, "A channel");
            assert_eq!(s.main_name().await, "A channel");
            assert_eq!(s.deleted(), ["old-cover"]);
        }

        #[tokio::test]
        async fn an_edit_waits_for_an_earlier_one_of_the_same_channel() {
            let s = Scene::new().await;
            let holder = Arc::new(Staging::memory());
            let picked = staged(&holder, b"a face").await;
            // The earlier edit, stuck waiting on the device holding its image.
            let mut earlier = editing(s.main_id());
            if let Work::EditChannel { avatar, device, .. } = &mut earlier {
                *avatar = set(&picked);
                *device = Some(holder.device().into());
            }
            s.accept_work("a1", earlier).await;
            let mut later = editing(s.main_id());
            if let Work::EditChannel { name, .. } = &mut later {
                *name = Some("Later".into());
            }
            s.accept_work("b1", later).await;
            // An edit of another channel does not wait on it.
            let mut elsewhere = editing(pin_crypto::channel_id(&s.other));
            if let Work::EditChannel { name, .. } = &mut elsewhere {
                *name = Some("Elsewhere".into());
            }
            s.accept_work("c1", elsewhere).await;

            let mut schedule = HashMap::new();
            let first = pass(&s, &mut schedule, 0).await;
            assert_eq!(first.failed, 2);
            assert_eq!(first.finished, 1);
            let pending = s.pending().await;
            let error_of = |id: &str| {
                pending
                    .iter()
                    .find(|(i, _)| i == id)
                    .and_then(|(_, p)| p.last_error.clone())
            };
            assert_eq!(error_of("b1").as_deref(), Some(WAITING_ON_EARLIER_EDIT));
            assert_eq!(s.commits(), [pin_crypto::channel_id(&s.other)]);

            assert!(s.cancel("a1").await.get("error").is_none());
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 2);
            assert_eq!(s.manifest_of(&s.main).await.name, "Later");
        }

        #[tokio::test]
        async fn an_edit_cancelled_before_its_commit_gives_back_its_upload() {
            let s = Scene::new().await;
            s.with_images().await;
            let mut work = editing(s.main_id());
            if let Work::EditChannel { avatar, upload, .. } = &mut work {
                *avatar = set("x");
                *upload = Some(ChannelUpload {
                    avatar: Some(pin_manifest::ChannelImage {
                        item_url: "sia://made".into(),
                        mime_type: "image/png".into(),
                        content_hash: None,
                        byte_size: None,
                    }),
                    cover: None,
                    objects: vec!["made".into()],
                });
            }
            s.accept_work("e1", work).await;
            assert!(s.cancel("e1").await.get("error").is_none());
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(s.deleted(), ["made"]);
            assert!(s.commits().is_empty());
            assert_eq!(
                s.manifest_of(&s.main).await.avatar.unwrap().item_url,
                OLD_AVATAR
            );
        }

        #[tokio::test]
        async fn a_cancel_landing_during_the_upload_stops_the_commit() {
            let s = Scene::new().await;
            s.with_images().await;
            let staging = Arc::new(Staging::memory());
            let picked = staged(&staging, b"a face").await;
            let mut work = editing(s.main_id());
            if let Work::EditChannel { avatar, device, .. } = &mut work {
                *avatar = set(&picked);
                *device = Some(staging.device().into());
            }
            s.accept_work("e1", work).await;
            s.publisher.state.lock().unwrap().cancel_after_upload = Some("e1".into());
            let ctx = s.ctx_with(&staging);
            assert_eq!(pass_with(&ctx, &mut HashMap::new(), 0).await.finished, 1);

            assert!(s.commits().is_empty());
            assert_eq!(s.deleted(), ["up0-0"]);
            assert!(staging.finished().await.unwrap().is_empty(), "released");
        }

        #[tokio::test]
        async fn an_edit_of_a_channel_deleted_meanwhile_gives_back_its_upload_and_ends() {
            let s = Scene::new().await;
            let gone = pin_crypto::channel_id(&pin_derive::hkdf32(b"elsewhere", b"x"));
            let mut work = editing(gone);
            if let Work::EditChannel { upload, .. } = &mut work {
                *upload = Some(ChannelUpload {
                    avatar: None,
                    cover: None,
                    objects: vec!["made".into()],
                });
            }
            s.accept_work("e1", work).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(s.deleted(), ["made"]);
            assert!(s.commits().is_empty());
        }

        #[tokio::test]
        async fn a_commit_run_again_does_not_free_its_own_upload() {
            // A crash after the commit and before it was recorded: the manifest already
            // names this edit's upload, and the step that records what it replaces runs again.
            let s = Scene::new().await;
            s.with_images().await;
            let mine = "sia://host/objects/mine/shared#encryption_key=m";
            let mut m = s.manifest_of(&s.main).await;
            m.avatar = Some(pin_manifest::ChannelImage {
                item_url: mine.into(),
                mime_type: "image/png".into(),
                content_hash: None,
                byte_size: None,
            });
            write_manifest(
                &s.me.doc,
                s.me.author_id,
                &s.me.app_key,
                &s.main,
                &serde_json::to_string(&m).unwrap(),
            )
            .await;
            let mut work = editing(s.main_id());
            if let Work::EditChannel { avatar, upload, .. } = &mut work {
                *avatar = set("x");
                *upload = Some(ChannelUpload {
                    avatar: m.avatar.clone(),
                    cover: None,
                    objects: vec!["mine".into()],
                });
            }
            s.accept_work("e1", work).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.deleted().is_empty(), "{:?}", s.deleted());
            assert_eq!(s.manifest_of(&s.main).await.avatar.unwrap().item_url, mine);
        }

        #[tokio::test]
        async fn what_an_edit_replaces_is_freed_even_when_its_commit_landed_unrecorded() {
            // Once the commit lands, the manifest no longer names the old cover: only the
            // record made before it says what to free.
            let s = Scene::new().await;
            s.with_images().await;
            s.publisher
                .state
                .lock()
                .unwrap()
                .landing_then_failing_commits = 1;
            let mut work = editing(s.main_id());
            if let Work::EditChannel { cover, .. } = &mut work {
                *cover = Some(ChannelImageChange::Remove);
            }
            s.accept_work("e1", work).await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            assert_eq!(
                s.manifest_of(&s.main).await.cover,
                None,
                "the commit landed"
            );
            assert!(s.deleted().is_empty());

            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(s.deleted(), ["old-cover"]);
        }

        #[tokio::test]
        async fn a_replaced_image_that_will_not_delete_stays_recorded_and_is_retried() {
            let s = Scene::new().await;
            s.with_images().await;
            s.publisher
                .state
                .lock()
                .unwrap()
                .failing_deletes
                .insert("old-cover".into());
            let mut work = editing(s.main_id());
            if let Work::EditChannel { cover, .. } = &mut work {
                *cover = Some(ChannelImageChange::Remove);
            }
            s.accept_work("e1", work).await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            assert_eq!(s.manifest_of(&s.main).await.cover, None, "committed first");

            s.publisher.state.lock().unwrap().failing_deletes.clear();
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(s.deleted(), ["old-cover"]);
            assert_eq!(s.commits().len(), 1, "not committed again");
        }

        #[tokio::test]
        async fn an_edit_is_refused_what_it_cannot_do_and_a_committed_one_cannot_be_cancelled() {
            let s = Scene::new().await;
            let staging = Staging::memory();
            let picked = staged(&staging, b"a face").await;
            let main = s.main_id();

            let stranger = s
                .edit_call(
                    &staging,
                    serde_json::json!({ "verb": "edit-channel", "channelID": "nope", "name": "x" }),
                )
                .await;
            assert_eq!(stranger["error"]["kind"], "not-found", "{stranger}");
            let unnamed = s
                .edit_call(
                    &staging,
                    serde_json::json!({ "verb": "edit-channel", "channelID": main, "name": "  " }),
                )
                .await;
            assert_eq!(unnamed["error"]["kind"], "invalid", "{unnamed}");
            let nothing = s
                .edit_call(
                    &staging,
                    serde_json::json!({ "verb": "edit-channel", "channelID": main }),
                )
                .await;
            assert_eq!(nothing["error"]["kind"], "invalid", "{nothing}");
            let missing = s
                .edit_call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-channel",
                        "channelID": main,
                        "avatar": { "set": { "stagedID": "nope", "mimeType": "image/png" } },
                    }),
                )
                .await;
            assert_eq!(missing["error"]["kind"], "not-found", "{missing}");
            assert!(s.pending().await.is_empty());

            let accepted = s
                .edit_call(
                    &staging,
                    serde_json::json!({
                        "verb": "edit-channel",
                        "channelID": main,
                        "name": " Renamed ",
                        "description": " about ",
                        "avatar": { "set": { "stagedID": picked, "mimeType": "image/png" } },
                        "cover": "remove",
                    }),
                )
                .await;
            assert!(accepted.get("error").is_none(), "{accepted}");
            let mut expected = editing(main.clone());
            if let Work::EditChannel {
                name,
                description,
                avatar,
                cover,
                device,
                ..
            } = &mut expected
            {
                *name = Some("Renamed".into());
                *description = Some("about".into());
                *avatar = set(&picked);
                *cover = Some(ChannelImageChange::Remove);
                *device = Some(staging.device().into());
            }
            assert_eq!(s.pending().await[0].1.work, expected);

            if let Work::EditChannel { committed, .. } = &mut expected {
                *committed = true;
            }
            s.accept_work("e1", expected).await;
            assert_eq!(s.cancel("e1").await["error"]["kind"], "invalid");
        }
    }

    mod block {
        use super::*;

        const THEIR_KEY: [u8; 32] = [5; 32];
        const THEIR_POST: &str = "2026-11-01T00:00:00.000Z";
        const THEIR_COMMENT: &str = "2026-11-01T01:00:00.000Z";

        fn them() -> String {
            crate::own_did(&[9u8; 32])
        }

        fn theirs() -> String {
            pin_crypto::channel_id(&THEIR_KEY)
        }

        fn their_post() -> crate::gesture::Endorsed {
            crate::gesture::Endorsed::Post {
                channel_id: theirs(),
                published_at: THEIR_POST.into(),
                attachment: None,
            }
        }

        fn elses_comment() -> crate::gesture::Endorsed {
            crate::gesture::Endorsed::Comment {
                actor: crate::own_did(&[8u8; 32]),
                created_at: THEIR_COMMENT.into(),
            }
        }

        fn their_comment() -> crate::gesture::Endorsed {
            crate::gesture::Endorsed::Comment {
                actor: them(),
                created_at: THEIR_COMMENT.into(),
            }
        }

        impl Scene {
            /// This identity's relations with them: followed as a person and their channel,
            /// the channel watched, a like and a pin of theirs, a repost of their post in the
            /// main channel, and them seated in the other channel. And a like of somebody
            /// else's, which a block of them leaves.
            async fn related_to_them(&self) {
                let channel = |k: &[u8; 32], visibility: &str| {
                    serde_json::json!({
                        "channelID": pin_crypto::channel_id(k),
                        "channelKey": pin_crypto::channel_key_to_base64(k),
                        "name": "A channel",
                        "visibility": visibility,
                    })
                };
                self.me
                    .set_settings(serde_json::json!({
                        "myChannels": [channel(&self.main, "public"), channel(&self.other, "private")],
                        "subscriptions": [{
                            "channelID": theirs(),
                            "channelKey": pin_crypto::channel_key_to_base64(&THEIR_KEY),
                            "didDht": them(),
                        }],
                        "follows": [{ "channelID": theirs(), "didDht": them() }],
                        "handleFollows": [them()],
                    }))
                    .await;
                let g = self.gestures();
                crate::gesture::endorse(&g, "like", &their_post(), "hash-post", Some(&them()), NOW)
                    .await
                    .unwrap();
                crate::gesture::endorse(
                    &g,
                    "like",
                    &crate::gesture::Endorsed::Post {
                        channel_id: "somebodyelse0001".into(),
                        published_at: THEIR_POST.into(),
                        attachment: None,
                    },
                    "hash-else",
                    Some(&crate::own_did(&[8u8; 32])),
                    NOW,
                )
                .await
                .unwrap();
                crate::gesture::endorse(
                    &g,
                    "repost",
                    &their_post(),
                    "hash-post",
                    Some(&them()),
                    NOW,
                )
                .await
                .unwrap();
                crate::gesture::endorse(&g, "pin", &their_comment(), "hash-comment", None, NOW)
                    .await
                    .unwrap();
                let mut pin = library_pin(
                    "kept",
                    Some(crate::pins::PinOrigin {
                        channel_id: theirs(),
                        published_at: THEIR_POST.into(),
                        comment_actor: Some(them()),
                        comment_created_at: Some(THEIR_COMMENT.into()),
                        comment_file_hash: None,
                    }),
                );
                pin.item.content_hash = Some("hash-comment".into());
                crate::pins::write_pin(&self.me.doc, self.me.author_id, &self.me.app_key, &pin)
                    .await
                    .unwrap();
                // And a kept comment of somebody else's, which a block of them leaves.
                let mut elses = library_pin(
                    "kept-elses",
                    Some(crate::pins::PinOrigin {
                        comment_actor: Some(crate::own_did(&[8u8; 32])),
                        ..pin.origin.clone().unwrap()
                    }),
                );
                elses.item.content_hash = Some("hash-comment".into());
                crate::pins::write_pin(&self.me.doc, self.me.author_id, &self.me.app_key, &elses)
                    .await
                    .unwrap();
                crate::gesture::endorse(&g, "pin", &elses_comment(), "hash-comment", None, NOW)
                    .await
                    .unwrap();
                write_manifest(
                    &self.me.doc,
                    self.me.author_id,
                    &self.me.app_key,
                    &self.main,
                    &manifest(
                        serde_json::json!([item("kept", KEPT_AT, None)]),
                        Some(serde_json::json!([{
                            "didDht": them(),
                            "channelID": theirs(),
                            "publishedAt": THEIR_POST,
                            "repostedAt": KEPT_AT,
                            "cachedName": "Theirs",
                        }])),
                    ),
                )
                .await;
                crate::members::invite(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &self.me.app_key,
                    &self.other,
                    &them(),
                    &[3u8; 32],
                    NOW,
                    &Default::default(),
                )
                .await
                .unwrap();
            }

            async fn settings_now(&self) -> crate::settings::Settings {
                crate::settings::read(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &self.me.app_key,
                )
                .await
                .unwrap()
                .unwrap()
            }

            async fn endorsement(
                &self,
                kind: &str,
                target: &crate::gesture::Endorsed,
            ) -> Option<pin_engagement::Endorsement> {
                read_record(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    pin_derive::ENDORSE_COLLECTION,
                    &crate::gesture::endorse_rkey(kind, target),
                )
                .await
                .unwrap()
                .map(|raw| serde_json::from_slice(&raw).unwrap())
            }

            async fn block_record(&self) -> Option<crate::moderation::Block> {
                read_record(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    pin_derive::BLOCK_COLLECTION,
                    &them(),
                )
                .await
                .unwrap()
                .map(|raw| serde_json::from_slice(&raw).unwrap())
            }

            async fn their_seat_removed(&self) -> bool {
                crate::members::roster(
                    &self.me.doc,
                    &self.me.blobs,
                    self.me.author_id,
                    &pin_crypto::channel_id(&self.other),
                )
                .await
                .unwrap()
                .iter()
                .any(|seat| seat.did == them() && seat.removed_at.is_some())
            }

            async fn send(&self, id: &str, command: serde_json::Value) -> serde_json::Value {
                let request = serde_json::json!({ "id": id, "command": command }).to_string();
                serde_json::from_str(&crate::api::call(&self.gestures(), &request, NOW).await)
                    .unwrap()
            }

            async fn block_them(&self) -> serde_json::Value {
                self.send(
                    "k1",
                    serde_json::json!({
                        "verb": "block",
                        "did": them(),
                        "removeFrom": [pin_crypto::channel_id(&self.other)],
                        "leave": [theirs()],
                    }),
                )
                .await
            }
        }

        #[tokio::test]
        async fn a_block_takes_what_it_found_and_records_it() {
            let s = Scene::new().await;
            s.related_to_them().await;
            assert!(s.block_them().await.get("error").is_none());
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.finished, 1);
            directory_pass(&s.me).await;

            let block = s.block_record().await.expect("blocked");
            assert_eq!(block.at, NOW);
            let undo = &block.undo;
            assert!(undo.person);
            assert_eq!(
                undo.follows,
                vec![crate::moderation::FollowEdge {
                    did_dht: them(),
                    channel_id: theirs(),
                }]
            );
            assert_eq!(
                undo.likes,
                vec![crate::moderation::UndoneLike {
                    channel_id: theirs(),
                    published_at: THEIR_POST.into(),
                    content_hash: Some("hash-post".into()),
                    attachment: None,
                }]
            );
            assert_eq!(undo.reposts.len(), 1);
            assert_eq!(undo.reposts[0].channel_id, s.main_id());
            assert_eq!(undo.reposts[0].content_hash.as_deref(), Some("hash-post"));
            assert_eq!(undo.members, vec![pin_crypto::channel_id(&s.other)]);
            assert_eq!(undo.left.len(), 1);
            assert_eq!(undo.left[0].channel_id, theirs());
            assert_eq!(undo.left[0].did_dht, them());

            let settings = s.settings_now().await;
            assert!(
                settings.followed_people.is_empty(),
                "unfollowed as a person"
            );
            assert!(
                settings.followed_channels.is_empty(),
                "their channel unfollowed"
            );
            assert!(settings.watches.is_empty(), "their channel left");
            assert!(
                s.endorsement("like", &their_post()).await.is_none(),
                "like withdrawn"
            );
            assert!(
                s.endorsement("pin", &their_comment()).await.is_none(),
                "pin endorsement withdrawn"
            );
            assert!(
                s.endorsement("pin", &elses_comment()).await.is_some(),
                "a pin of somebody else's stays counted"
            );
            assert!(
                s.endorsement(
                    "like",
                    &crate::gesture::Endorsed::Post {
                        channel_id: "somebodyelse0001".into(),
                        published_at: THEIR_POST.into(),
                        attachment: None,
                    }
                )
                .await
                .is_some(),
                "somebody else's like stays"
            );
            assert!(s.their_seat_removed().await);
            let request = read_record(
                &s.me.doc,
                &s.me.blobs,
                s.me.author_id,
                pin_derive::JOIN_REQUEST_COLLECTION,
                &theirs(),
            )
            .await
            .unwrap()
            .expect("a withdrawal knocked to them");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&request).unwrap()["withdrawn"],
                true
            );
            let pending = s.pending().await;
            assert_eq!(pending.len(), 1, "the block done, an unrepost sent");
            let Work::Unrepost { channel_id, target } = &pending[0].1.work else {
                panic!("an unrepost");
            };
            assert_eq!(channel_id, &s.main_id());
            assert_eq!(target.channel_id, theirs());

            // The unrepost takes the portal down.
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert!(s
                .manifest_of(&s.main)
                .await
                .reposts
                .unwrap_or_default()
                .is_empty());
        }

        #[tokio::test]
        async fn an_unblock_puts_back_what_the_block_took_and_offers_the_rest() {
            let s = Scene::new().await;
            s.related_to_them().await;
            s.block_them().await;
            let mut schedule = HashMap::new();
            pass(&s, &mut schedule, 0).await;
            pass(&s, &mut schedule, 3600).await;

            assert!(s
                .send(
                    "u1",
                    serde_json::json!({ "verb": "unblock", "did": them() })
                )
                .await
                .get("error")
                .is_none());
            assert_eq!(pass(&s, &mut schedule, 7200).await.finished, 1);
            assert!(s.block_record().await.is_none(), "lifted");
            let settings = s.settings_now().await;
            assert!(settings.followed_people.iter().any(|p| p.did == them()));
            assert!(settings
                .followed_channels
                .iter()
                .any(|f| f.channel_id == theirs()));
            assert!(
                settings.watches.is_empty(),
                "a channel left is offered, not rejoined"
            );
            assert!(
                s.their_seat_removed().await,
                "a removal is offered back, not undone"
            );
            let like = s
                .endorsement("like", &their_post())
                .await
                .expect("liked again");
            assert_eq!(like.version, "hash-post");
            assert_eq!(like.reference.unwrap().did_dht, them());

            // The repost goes back up as its own command.
            assert_eq!(pass(&s, &mut schedule, 10800).await.finished, 1);
            let reposts = s.manifest_of(&s.main).await.reposts.unwrap_or_default();
            assert_eq!(reposts.len(), 1);
            assert_eq!(reposts[0].channel_id, theirs());
            assert_eq!(reposts[0].cached_name.as_deref(), Some("Theirs"));
        }

        #[tokio::test]
        async fn a_block_and_an_unblock_land_in_the_order_they_were_made() {
            let s = Scene::new().await;
            s.related_to_them().await;
            // The unblock sorts first by id and was made later: it waits for the block.
            let write = |id: &'static str, work: Work, at: &'static str| {
                let doc = s.me.doc.clone();
                let author = s.me.author_id;
                async move {
                    let pending = Pending {
                        work,
                        at: at.into(),
                        last_error: None,
                        cancelled: false,
                    };
                    write_record(
                        &doc,
                        author,
                        pin_derive::PENDING_COLLECTION,
                        &pin_derive::pending_rkey(id),
                        serde_json::to_vec(&pending).unwrap(),
                    )
                    .await
                    .unwrap();
                }
            };
            write(
                "a-unblock",
                Work::Unblock {
                    did: them(),
                    undo: None,
                    done: Vec::new(),
                },
                "2026-11-20T00:00:00.000Z",
            )
            .await;
            write(
                "z-block",
                Work::Block {
                    did: them(),
                    remove_from: Vec::new(),
                    leave: Vec::new(),
                    undo: None,
                    done: Vec::new(),
                },
                NOW,
            )
            .await;
            // Run the unblock while the block is still pending, whatever order the loop
            // would list them in: it waits.
            let unblock = s
                .pending()
                .await
                .into_iter()
                .find(|(id, _)| id == "a-unblock")
                .unwrap()
                .1;
            assert_eq!(
                finish(&s.ctx(), "a-unblock", unblock, NOW).await,
                Err(WAITING_ON_EARLIER_BLOCK.to_string())
            );
            assert!(s.block_record().await.is_none(), "nothing done yet");

            let mut schedule = HashMap::new();
            pass(&s, &mut schedule, 0).await;
            pass(&s, &mut schedule, 3600).await;
            assert!(s.block_record().await.is_none(), "blocked, then lifted");
            assert!(
                !s.pending()
                    .await
                    .iter()
                    .any(|(_, p)| matches!(p.work, Work::Block { .. } | Work::Unblock { .. })),
                "both finished"
            );
        }

        #[tokio::test]
        async fn a_block_that_fails_partway_finishes_with_what_it_recorded() {
            // The block record is written before every step, so a retry finds a block
            // standing: only what the block recorded before writing it says to go on.
            let s = Scene::new().await;
            s.related_to_them().await;
            let other = pin_crypto::channel_id(&s.other);
            let broken = pin_derive::member_rkey(&other, "broken");
            write_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::MEMBERS_COLLECTION,
                &broken,
                b"not a seat".to_vec(),
            )
            .await
            .unwrap();
            s.block_them().await;
            let mut schedule = HashMap::new();
            assert_eq!(
                pass(&s, &mut schedule, 0).await.failed,
                1,
                "the roster will not read"
            );
            assert!(s.block_record().await.is_some());

            delete_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::MEMBERS_COLLECTION,
                &broken,
            )
            .await
            .unwrap();
            assert!(
                !s.their_seat_removed().await,
                "not removed on the first pass"
            );
            let second = pass(&s, &mut schedule, 3600).await;
            assert!(second.finished >= 1);
            assert!(s.their_seat_removed().await, "the rest done on the retry");
            assert!(
                s.settings_now().await.watches.is_empty(),
                "and the leave after it"
            );
        }

        #[tokio::test]
        async fn blocking_somebody_already_blocked_changes_nothing() {
            let s = Scene::new().await;
            s.related_to_them().await;
            crate::moderation::block(
                &s.me.doc,
                &s.me.blobs,
                s.me.author_id,
                &them(),
                "2026-10-01T00:00:00.000Z",
                &Default::default(),
            )
            .await
            .unwrap();
            s.block_them().await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(
                s.block_record().await.unwrap().at,
                "2026-10-01T00:00:00.000Z"
            );
            assert_eq!(
                s.settings_now().await.followed_people.len(),
                1,
                "nothing taken"
            );
            assert!(s.endorsement("like", &their_post()).await.is_some());
        }

        #[tokio::test]
        async fn a_block_is_refused_what_it_cannot_do_and_cannot_be_cancelled() {
            let s = Scene::new().await;
            s.related_to_them().await;
            let me = crate::own_did(&s.me.app_key);
            let refused = |answer: serde_json::Value, kind: &str| {
                assert_eq!(answer["error"]["kind"], kind, "{answer}");
            };
            refused(
                s.send(
                    "r1",
                    serde_json::json!({ "verb": "block", "did": "nobody" }),
                )
                .await,
                "invalid",
            );
            refused(
                s.send("r2", serde_json::json!({ "verb": "block", "did": me }))
                    .await,
                "invalid",
            );
            refused(
                s.send(
                    "r3",
                    serde_json::json!({ "verb": "block", "did": them(), "removeFrom": [theirs()] }),
                )
                .await,
                "not-found",
            );
            refused(
                s.send(
                    "r4",
                    serde_json::json!({ "verb": "block", "did": them(), "leave": [s.main_id()] }),
                )
                .await,
                "not-found",
            );
            assert!(s.pending().await.is_empty());
            assert!(s.block_them().await.get("error").is_none());
            refused(s.cancel("k1").await, "invalid");
            assert!(s
                .send(
                    "u1",
                    serde_json::json!({ "verb": "unblock", "did": them() })
                )
                .await
                .get("error")
                .is_none());
            refused(s.cancel("u1").await, "invalid");
        }
    }

    mod pinning {
        use super::*;
        use crate::pins::{PinComment, PinTarget, PinnedRecord};

        const THEIR_POST: &str = "2026-11-03T00:00:00.000Z";
        const THEIR_COMMENT: &str = "2026-11-04T00:00:00.000Z";

        fn their_key() -> [u8; 32] {
            [42u8; 32]
        }

        fn them() -> String {
            crate::own_did(&[8u8; 32])
        }

        fn theirs() -> String {
            pin_crypto::channel_id(&their_key())
        }

        /// The scene, reading a channel of theirs: one post with a photo, and under it a
        /// comment of theirs with words and a file.
        async fn scene() -> Scene {
            let s = Scene::new().await;
            let channel = |k: &[u8; 32]| {
                serde_json::json!({
                    "channelID": pin_crypto::channel_id(k),
                    "channelKey": pin_crypto::channel_key_to_base64(k),
                    "name": "A channel",
                    "visibility": "public",
                })
            };
            s.me.set_settings(serde_json::json!({
                "myChannels": [channel(&s.main), channel(&s.other)],
                "subscriptions": [{
                    "channelID": theirs(),
                    "channelKey": pin_crypto::channel_key_to_base64(&their_key()),
                    "didDht": them(),
                }],
            }))
            .await;
            let comment: pin_engagement::Endorsement = serde_json::from_value(serde_json::json!({
                "kind": "comment",
                "actor": them(),
                "subject": "the post's subject",
                "version": "",
                "createdAt": THEIR_COMMENT,
                "sig": "sig-comment",
                "body": "their words",
                "bodyURL": "sia://their-words",
                "attachments": [{
                    "url": "sia://their-file",
                    "mimeType": "image/png",
                    "byteSize": 5,
                    "contentHash": "hash-their-file",
                }],
            }))
            .unwrap();
            let mut manifest: serde_json::Value = serde_json::from_str(&manifest(
                serde_json::json!([item(
                    "their-body",
                    THEIR_POST,
                    Some(("their-photo", "hash-their-photo"))
                )]),
                None,
            ))
            .unwrap();
            manifest["name"] = "Theirs".into();
            s.publisher.state.lock().unwrap().channels.insert(
                theirs(),
                crate::ChannelVisit::Read {
                    manifest,
                    tallies: None,
                    conversations: Some(
                        [(
                            "the post's subject".to_string(),
                            pin_engagement::Conversation {
                                comments: vec![comment],
                                updated_at: NOW.into(),
                                withheld: Vec::new(),
                            },
                        )]
                        .into_iter()
                        .collect(),
                    ),
                    freshness: crate::ladder::Freshness::Fresh,
                },
            );
            s
        }

        fn target(comment: bool, file: Option<&str>) -> PinTarget {
            PinTarget {
                channel_id: theirs(),
                published_at: THEIR_POST.into(),
                comment: comment.then(|| PinComment {
                    actor: them(),
                    created_at: THEIR_COMMENT.into(),
                }),
                file: file.map(String::from),
            }
        }

        fn pin_of(target: PinTarget) -> Work {
            Work::Pin {
                target,
                pinned_at: NOW.into(),
                pin: None,
                removed: None,
            }
        }

        fn unpin_of(target: PinTarget) -> Work {
            Work::Unpin {
                target,
                removed: None,
            }
        }

        async fn held(s: &Scene) -> Vec<PinnedRecord> {
            crate::pins::read_pins(&s.me.doc, &s.me.blobs, s.me.author_id, &s.me.app_key)
                .await
                .unwrap()
                .pins
                .into_iter()
                .map(|(_, p)| p)
                .collect()
        }

        fn pinned(s: &Scene) -> Vec<String> {
            s.publisher
                .state
                .lock()
                .unwrap()
                .steps
                .iter()
                .filter_map(|step| step.strip_prefix("pin ").map(String::from))
                .collect()
        }

        #[tokio::test]
        async fn a_pin_of_a_post_keeps_it_and_every_file_of_it() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(pinned(&s), ["sia://their-body", "sia://their-photo"]);
            let held = held(&s).await;
            assert_eq!(held.len(), 1);
            let pin = &held[0];
            assert_eq!(pin.channel.channel_id, theirs());
            assert_eq!(pin.channel.author_handle, them());
            assert_eq!(pin.channel.name, "Theirs");
            assert_eq!(pin.item.published_at, THEIR_POST);
            assert_eq!(pin.object_id, "their-body");
            assert_eq!(pin.attachment_object_ids, ["their-photo"]);
            assert_eq!(pin.origin, None);
            assert_eq!(pin.target(), target(false, None));
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_pin_of_a_file_keeps_it_alone_in_the_library() {
            let s = scene().await;
            let t = target(false, Some("hash-their-photo"));
            s.accept_work("p1", pin_of(t.clone())).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            assert_eq!(pinned(&s), ["sia://their-photo"]);
            let pin = held(&s).await.remove(0);
            assert_eq!(pin.channel.channel_id, crate::pins::LIBRARY_CHANNEL_ID);
            assert_eq!(pin.item.item_url, "sia://their-photo");
            assert_eq!(pin.item.published_at, NOW, "a library pin is at its moment");
            assert_eq!(pin.object_id, "their-photo");
            assert_eq!(pin.target(), t);
        }

        #[tokio::test]
        async fn a_pin_of_a_comment_and_one_of_its_file_keep_each() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(true, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            let words = held(&s).await.remove(0);
            assert_eq!(words.item.item_url, "sia://their-words");
            assert_eq!(words.item.summary.as_deref(), Some("their words"));
            assert_eq!(words.item.content_hash.as_deref(), Some("sig-comment"));
            assert_eq!(words.target(), target(true, None));

            // A second pin at the same moment would land on the same rkey; a minute on.
            s.accept_work(
                "p2",
                Work::Pin {
                    target: target(true, Some("hash-their-file")),
                    pinned_at: "2026-11-19T12:01:00.000Z".into(),
                    pin: None,
                    removed: None,
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            let file = held(&s)
                .await
                .into_iter()
                .find(|p| p.item.item_url == "sia://their-file")
                .expect("the file kept");
            assert_eq!(file.target(), target(true, Some("hash-their-file")));
            assert_eq!(file.endorses(), None, "a comment's file endorses nothing");
        }

        #[tokio::test]
        async fn a_pin_already_kept_as_it_reads_pins_nothing() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            s.accept_work("p2", pin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(pinned(&s).len(), 2, "pinned once, by the first");
            assert_eq!(held(&s).await.len(), 1);
        }

        #[tokio::test]
        async fn a_pin_of_an_edited_post_replaces_the_copy_and_frees_the_old_one() {
            let s = scene().await;
            let mut old = held_post();
            old.object_id = "old-body".into();
            old.item.item_url = "sia://old-body".into();
            old.item.content_hash = Some("hash-old".into());
            old.attachment_object_ids = vec!["their-photo".into()];
            crate::pins::write_pin(&s.me.doc, s.me.author_id, &s.me.app_key, &old)
                .await
                .unwrap();
            s.accept_work("p1", pin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);

            let held = held(&s).await;
            assert_eq!(held.len(), 1, "the same record, rewritten");
            assert_eq!(held[0].object_id, "their-body");
            assert_eq!(
                s.deleted(),
                ["old-body"],
                "the photo is held by the new copy"
            );
        }

        /// A pin of their post, as the scene's first pin writes it.
        fn held_post() -> PinnedRecord {
            serde_json::from_value(serde_json::json!({
                "item": item("their-body", THEIR_POST, Some(("their-photo", "hash-their-photo"))),
                "channel": { "authorHandle": them(), "channelID": theirs(), "name": "Theirs" },
                "objectID": "their-body",
                "attachmentObjectIDs": ["their-photo"],
                "pinnedAt": NOW,
            }))
            .unwrap()
        }

        #[tokio::test]
        async fn an_unpin_deletes_the_record_and_frees_what_nothing_else_holds() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(false, None))).await;
            s.accept_work(
                "p2",
                Work::Pin {
                    target: target(false, Some("hash-their-photo")),
                    pinned_at: "2026-11-19T12:01:00.000Z".into(),
                    pin: None,
                    removed: None,
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 2);

            s.accept_work("u1", unpin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            let held = held(&s).await;
            assert_eq!(held.len(), 1, "the file pin stays");
            assert_eq!(held[0].target(), target(false, Some("hash-their-photo")));
            assert_eq!(
                s.deleted(),
                ["their-body"],
                "the photo is held by the file pin"
            );
        }

        #[tokio::test]
        async fn an_unpin_of_nothing_kept_does_nothing() {
            let s = scene().await;
            s.accept_work("u1", unpin_of(target(false, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.deleted().is_empty());
        }

        #[tokio::test]
        async fn an_unpin_waits_for_an_earlier_pin_of_the_same_thing() {
            let s = scene().await;
            s.accept_work("a-pin", pin_of(target(false, None))).await;
            s.accept_work("b-unpin", unpin_of(target(false, None)))
                .await;
            let unpin = s
                .pending()
                .await
                .into_iter()
                .find(|(id, _)| id == "b-unpin")
                .unwrap()
                .1;
            assert_eq!(
                finish(&s.ctx(), "b-unpin", unpin, NOW).await,
                Err(WAITING_ON_EARLIER_PIN.to_string())
            );
            assert!(held(&s).await.is_empty(), "the unpin did nothing yet");

            let mut schedule = HashMap::new();
            pass(&s, &mut schedule, 0).await;
            pass(&s, &mut schedule, 3600).await;
            assert!(s.pending().await.is_empty());
            assert!(held(&s).await.is_empty(), "pinned, then unpinned");
        }

        #[tokio::test]
        async fn a_cancelled_pin_gives_back_what_it_pinned() {
            let s = scene().await;
            let pending = Pending {
                work: Work::Pin {
                    target: target(false, None),
                    pinned_at: NOW.into(),
                    pin: Some(held_post()),
                    removed: None,
                },
                at: NOW.into(),
                last_error: None,
                cancelled: true,
            };
            finish(&s.ctx(), "p1", pending, NOW).await.unwrap();
            assert!(held(&s).await.is_empty());
            assert_eq!(s.deleted(), ["their-body", "their-photo"]);
        }

        #[tokio::test]
        async fn a_pin_of_a_channel_that_will_not_read_is_retried_and_keeps_nothing() {
            let s = scene().await;
            s.publisher.state.lock().unwrap().channels.clear();
            s.accept_work("p1", pin_of(target(false, None))).await;
            let out = pass(&s, &mut HashMap::new(), 0).await;
            assert_eq!(out.failed, 1);
            assert!(held(&s).await.is_empty());
            assert!(pinned(&s).is_empty());
            let (_, pending) = s.pending().await.remove(0);
            assert!(pending.last_error.unwrap().contains("could not be read"));
        }

        #[tokio::test]
        async fn a_pin_whose_bytes_will_not_pin_is_retried() {
            let s = scene().await;
            s.publisher.state.lock().unwrap().failing_pins = 1;
            s.accept_work("p1", pin_of(target(false, None))).await;
            let mut schedule = HashMap::new();
            assert_eq!(pass(&s, &mut schedule, 0).await.failed, 1);
            assert!(held(&s).await.is_empty());
            assert_eq!(pass(&s, &mut schedule, 3600).await.finished, 1);
            assert_eq!(held(&s).await.len(), 1);
        }

        async fn endorsed_pin(s: &Scene, subject: &str) -> Option<pin_engagement::Endorsement> {
            read_record(
                &s.me.doc,
                &s.me.blobs,
                s.me.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, subject),
            )
            .await
            .unwrap()
            .and_then(|b| serde_json::from_slice(&b).ok())
        }

        #[tokio::test]
        async fn the_directory_pass_endorses_what_is_kept_and_own_posts_and_nothing_else() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(false, None))).await;
            s.accept_work(
                "p2",
                Work::Pin {
                    target: target(true, Some("hash-their-file")),
                    pinned_at: "2026-11-19T12:01:00.000Z".into(),
                    pin: None,
                    removed: None,
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 2);
            let stale = pin_crypto::engagement_subject("gone", POST_AT);
            s.endorse(pin_engagement::KIND_PIN, &stale).await;
            directory_pass(&s.me).await;

            let theirs_post = pin_crypto::engagement_subject(&theirs(), THEIR_POST);
            let theirs_pin = endorsed_pin(&s, &theirs_post).await.expect("their post");
            assert_eq!(theirs_pin.actor, crate::own_did(&s.me.app_key));
            for (channel, at) in [
                (s.main_id(), KEPT_AT),
                (s.main_id(), POST_AT),
                (pin_crypto::channel_id(&s.other), KEPT_AT),
            ] {
                assert!(
                    endorsed_pin(&s, &pin_crypto::engagement_subject(&channel, at))
                        .await
                        .is_some(),
                    "own post {channel} {at}"
                );
            }
            assert!(
                !s.endorsed(pin_engagement::KIND_PIN, &stale).await,
                "withdrawn"
            );
            assert!(
                endorsed_pin(&s, &pin_crypto::comment_subject(&them(), THEIR_COMMENT))
                    .await
                    .is_none(),
                "a comment's file is no pin of the comment"
            );
        }

        #[tokio::test]
        async fn a_block_withdraws_a_pin_endorsement_and_an_unblock_puts_it_back() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(true, None))).await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            let comment = pin_crypto::comment_subject(&them(), THEIR_COMMENT);
            directory_pass(&s.me).await;
            assert!(endorsed_pin(&s, &comment).await.is_some());

            crate::moderation::block(
                &s.me.doc,
                &s.me.blobs,
                s.me.author_id,
                &them(),
                NOW,
                &Default::default(),
            )
            .await
            .unwrap();
            directory_pass(&s.me).await;
            assert!(endorsed_pin(&s, &comment).await.is_none(), "held off");
            assert_eq!(held(&s).await.len(), 1, "still kept");

            crate::moderation::unblock(&s.me.doc, s.me.author_id, &them())
                .await
                .unwrap();
            directory_pass(&s.me).await;
            assert!(endorsed_pin(&s, &comment).await.is_some(), "back");
        }

        #[tokio::test]
        async fn nothing_is_withdrawn_while_a_pin_will_not_read() {
            let s = scene().await;
            let stale = pin_crypto::engagement_subject("gone", POST_AT);
            s.endorse(pin_engagement::KIND_PIN, &stale).await;
            write_record(
                &s.me.doc,
                s.me.author_id,
                pin_derive::PINNED_COLLECTION,
                "unreadable",
                b"not sealed".to_vec(),
            )
            .await
            .unwrap();
            directory_pass(&s.me).await;
            assert!(s.endorsed(pin_engagement::KIND_PIN, &stale).await);
        }

        fn pending_pins(pending: &[(String, Pending)]) -> Vec<(PinTarget, bool)> {
            pending
                .iter()
                .filter_map(|(_, p)| match &p.work {
                    Work::Pin { target, .. } => Some((target.clone(), p.cancelled)),
                    _ => None,
                })
                .collect()
        }

        #[tokio::test]
        async fn a_channel_pin_sends_a_pin_of_each_post_not_kept_and_they_keep_it() {
            let s = scene().await;
            s.accept_work(
                "c1",
                Work::PinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(
                pending_pins(&s.pending().await),
                [(target(false, None), false)],
                "one pin, of the one post"
            );
            assert!(pinned(&s).is_empty(), "the channel pin pins nothing itself");

            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert_eq!(held(&s).await.len(), 1);

            // Kept as it reads: a second channel pin sends nothing.
            s.accept_work(
                "c2",
                Work::PinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 1);
            assert!(s.pending().await.is_empty());
        }

        #[tokio::test]
        async fn a_channel_pin_brings_an_older_copy_up_to_date() {
            let s = scene().await;
            let mut old = held_post();
            old.item.item_url = "sia://old-body".into();
            crate::pins::write_pin(&s.me.doc, s.me.author_id, &s.me.app_key, &old)
                .await
                .unwrap();
            s.accept_work(
                "c1",
                Work::PinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            pass(&s, &mut HashMap::new(), 0).await;
            assert_eq!(
                pending_pins(&s.pending().await),
                [(target(false, None), false)]
            );
        }

        #[tokio::test]
        async fn a_channel_unpin_lets_its_posts_go_and_keeps_its_files() {
            let s = scene().await;
            s.accept_work("p1", pin_of(target(false, None))).await;
            s.accept_work(
                "p2",
                Work::Pin {
                    target: target(false, Some("hash-their-photo")),
                    pinned_at: "2026-11-19T12:01:00.000Z".into(),
                    pin: None,
                    removed: None,
                },
            )
            .await;
            assert_eq!(pass(&s, &mut HashMap::new(), 0).await.finished, 2);
            // A pin of another post, still pending when the channel is let go.
            let mut later = target(false, None);
            later.published_at = "2026-11-05T00:00:00.000Z".into();
            s.accept_work("p3", pin_of(later.clone())).await;

            s.accept_work(
                "u1",
                Work::UnpinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            let u1 = s
                .pending()
                .await
                .into_iter()
                .find(|(id, _)| id == "u1")
                .unwrap()
                .1;
            finish(&s.ctx(), "u1", u1, NOW).await.unwrap();

            let pending = s.pending().await;
            assert!(
                pending_pins(&pending).contains(&(later, true)),
                "the pending pin is cancelled"
            );
            let unpins: Vec<PinTarget> = pending
                .iter()
                .filter_map(|(_, p)| match &p.work {
                    Work::Unpin { target, .. } => Some(target.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(unpins.len(), 2, "the kept post and the pending one");
            assert!(unpins.contains(&target(false, None)));

            let mut schedule = HashMap::new();
            pass(&s, &mut schedule, 0).await;
            pass(&s, &mut schedule, 3600).await;
            let held = held(&s).await;
            assert_eq!(held.len(), 1, "the file kept on its own stays");
            assert_eq!(held[0].target(), target(false, Some("hash-their-photo")));
        }

        #[tokio::test]
        async fn a_channel_pin_waits_for_an_earlier_press_of_the_same_channel() {
            let s = scene().await;
            s.accept_work(
                "a-unpin",
                Work::UnpinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            s.accept_work(
                "b-pin",
                Work::PinChannel {
                    channel_id: theirs(),
                },
            )
            .await;
            let b = s
                .pending()
                .await
                .into_iter()
                .find(|(id, _)| id == "b-pin")
                .unwrap()
                .1;
            assert_eq!(
                finish(&s.ctx(), "b-pin", b, NOW).await,
                Err(WAITING_ON_EARLIER_PIN.to_string())
            );
        }

        #[tokio::test]
        async fn a_channel_of_ones_own_is_not_pinned() {
            let s = scene().await;
            let refused = crate::api::plan(
                &s.me.app_key,
                "c1",
                &crate::api::Command::PinChannel {
                    channel_id: s.main_id(),
                },
                crate::settings::read(&s.me.doc, &s.me.blobs, s.me.author_id, &s.me.app_key)
                    .await
                    .unwrap()
                    .as_ref(),
                &Default::default(),
                NOW,
            )
            .unwrap_err();
            assert_eq!(refused.kind, crate::api::ErrorKind::Invalid);
        }

        fn save_of(staged_id: &str, device: &str) -> Work {
            Work::SaveToLibrary {
                file: PostFile::Staged {
                    staged_id: staged_id.into(),
                    mime_type: "text/plain".into(),
                    filename: Some("notes.txt".into()),
                },
                saved_at: NOW.into(),
                device: Some(device.into()),
                pin: None,
            }
        }

        #[tokio::test]
        async fn a_saved_file_is_uploaded_and_kept_in_the_library() {
            let s = scene().await;
            let staging = Arc::new(Staging::memory());
            let file = staged(&staging, b"hello").await;
            s.accept_work("l1", save_of(&file, staging.device())).await;
            assert_eq!(
                pass_with(&s.ctx_with(&staging), &mut HashMap::new(), 0)
                    .await
                    .finished,
                1
            );

            assert_eq!(s.uploads(), vec![vec![b"hello".to_vec()]]);
            let pin = held(&s).await.remove(0);
            assert_eq!(pin.channel.channel_id, crate::pins::LIBRARY_CHANNEL_ID);
            assert_eq!(pin.item.title, "notes");
            assert_eq!(pin.item.filename.as_deref(), Some("notes.txt"));
            assert_eq!(pin.item.type_, pin_manifest::ItemType::File);
            assert_eq!(pin.item.published_at, NOW);
            assert_eq!(pin.item.byte_size, 5);
            assert_eq!(
                pin.item.content_hash,
                Some(pin_crypto::content_hash(b"hello"))
            );
            assert_eq!(pin.object_id, "up0-0");
            assert_eq!(pin.item.item_url, "sia://up0-0");
            assert_eq!(pin.endorses(), None, "nothing published, nothing counted");
            assert!(staging.finished().await.unwrap().is_empty(), "released");
        }

        #[tokio::test]
        async fn a_save_waits_for_the_device_holding_its_file() {
            let s = scene().await;
            let staging = Arc::new(Staging::memory());
            let file = staged(&staging, b"hello").await;
            s.accept_work("l1", save_of(&file, staging.device())).await;
            // Another instance: no store of its own, or not that one.
            let out = pass(&s, &mut HashMap::new(), 0).await;
            assert_eq!(out.failed, 1);
            assert!(s.uploads().is_empty());
            assert_eq!(
                s.pending().await[0].1.last_error.as_deref(),
                Some(WAITING_ON_DEVICE)
            );
        }

        #[tokio::test]
        async fn a_cancelled_save_gives_back_its_upload_and_keeps_nothing() {
            let s = scene().await;
            let staging = Arc::new(Staging::memory());
            let file = staged(&staging, b"hello").await;
            s.accept_work("l1", save_of(&file, staging.device())).await;
            s.publisher.state.lock().unwrap().cancel_after_upload = Some("l1".into());
            pass_with(&s.ctx_with(&staging), &mut HashMap::new(), 0).await;

            assert!(held(&s).await.is_empty());
            assert_eq!(s.deleted(), ["up0-0"]);
            assert!(staging.finished().await.unwrap().is_empty(), "released");
            assert!(s.pending().await.is_empty());
        }

        /// What the loop's sweep of unused staged files is told to leave alone (`Staging::unused`):
        /// a file a restart would otherwise remove before it is uploaded.
        #[test]
        fn a_library_save_names_its_staged_file_until_its_upload_is_recorded() {
            let mut work = save_of("staged-1", "device");
            assert_eq!(work.staged(), ["staged-1"]);
            if let Work::SaveToLibrary { pin, .. } = &mut work {
                *pin = Some(held_post());
            }
            assert!(work.staged().is_empty());
        }

        #[test]
        fn a_saved_file_is_titled_by_its_name() {
            assert_eq!(library_title(Some("notes.txt")), "notes");
            assert_eq!(library_title(Some("a.tar.gz")), "a.tar");
            assert_eq!(library_title(Some(".hidden")), ".hidden");
            assert_eq!(library_title(Some("README")), "README");
            assert_eq!(library_title(None), "");
        }
    }
}
