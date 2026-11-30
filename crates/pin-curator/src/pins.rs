//! What this identity keeps: one sealed record per pin under `pin/`, written only by the
//! Curator (the `pin` and `unpin` commands, `pending::pin` and `pending::unpin`), read by a
//! client as the `pins` read.
//!
//! A pin is custody — the bytes mirrored into this identity's Sia scope — AND, where there is
//! something to identify, a public statement that the thing was worth keeping: a `pin`
//! endorsement. The two are separate records because they have separate audiences, and the
//! endorsements are DERIVED from the records by one writer, `reconcile_endorsements`, which
//! owns every `pin` endorsement this identity holds — the ones for its pins and the author's
//! own pin on each of its own posts — so it may withdraw as well as fill.
//!
//! One record per pin rather than one list, so pins made on two devices merge by union. The
//! rkey is `(channelID, publishedAt)` of the item kept (`pin_derive::pinned_rkey`): a post
//! keeps its own pair across an edit, so updating a pin to the current version rewrites the
//! same record; a library pin's `publishedAt` is the moment it was pinned.

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::gesture::Endorsed;

/// The pseudo-channel a library pin sits under: bytes kept that were never published to a
/// channel of this identity's.
pub const LIBRARY_CHANNEL_ID: &str = "library";
/// What a library pin calls its channel.
pub const LIBRARY_CHANNEL_NAME: &str = "Library";

/// One pin, as the doc holds it. The frontend's `PinnedItemRef` mirrors it field for field.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PinnedRecord {
    /// What is kept, as it read when it was pinned.
    pub item: pin_manifest::ItemRef,
    /// Where it was published, or the library.
    pub channel: PinnedChannel,
    /// The object holding the item's bytes in this identity's scope.
    #[serde(rename = "objectID")]
    pub object_id: String,
    /// The objects holding its attachments, so an unpin can give back the whole post.
    #[serde(rename = "attachmentObjectIDs", default)]
    pub attachment_object_ids: Vec<String>,
    /// What a library pin is a copy of, when it is a copy of something: a post's file, a
    /// comment, or a comment's file. Absent on a pin of a post, and on a file saved straight to
    /// the library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PinOrigin>,
    /// When it was pinned.
    #[serde(rename = "pinnedAt")]
    pub pinned_at: String,
}

/// The channel a pin sits under.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PinnedChannel {
    /// Its author's did:dht, or empty when unknown and for the library.
    #[serde(rename = "authorHandle")]
    pub author_handle: String,
    #[serde(rename = "channelID")]
    pub channel_id: String,
    pub name: String,
}

/// Where a library pin came from. The post is named whatever was kept, since it locates the
/// channel whose counts the pin is reported in; a comment is named when the pin is of the
/// comment or one of its files; `commentFileHash` says it is a FILE of the comment, which has
/// to be told apart from keeping the comment itself — keeping somebody's picture alive is not
/// standing behind their words.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PinOrigin {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
    #[serde(
        rename = "commentActor",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub comment_actor: Option<String>,
    #[serde(
        rename = "commentCreatedAt",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub comment_created_at: Option<String>,
    #[serde(
        rename = "commentFileHash",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub comment_file_hash: Option<String>,
}

/// What a pin or an unpin is of, by ids:
///
/// - a post: its channel and `publishedAt`;
/// - one of a post's files: the same, and the file's content hash;
/// - a comment: the post it is said under, and its own address;
/// - one of a comment's files: the same, and the file's content hash;
/// - a file saved straight to the library (unpin only): `library` and its `publishedAt`.
///
/// A file is named by its content hash rather than its URL, because repack rewrites the URL
/// of the copy kept and the hash is what stays.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(deny_unknown_fields)]
pub struct PinTarget {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<PinComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// A comment's intrinsic address, as a pin target names it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(deny_unknown_fields)]
pub struct PinComment {
    pub actor: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl PinTarget {
    /// A target a `pin` may name: not the library, which holds nothing to pin from.
    pub fn pinnable(&self) -> Result<(), String> {
        if self.channel_id == LIBRARY_CHANNEL_ID {
            return Err("a file saved to the library is already kept".into());
        }
        Ok(())
    }
}

impl PinnedRecord {
    /// The rkey it is held at.
    pub fn rkey(&self) -> String {
        pin_derive::pinned_rkey(&self.channel.channel_id, &self.item.published_at)
    }

    /// What it is a pin of, as a command names it.
    pub fn target(&self) -> PinTarget {
        if self.channel.channel_id != LIBRARY_CHANNEL_ID {
            return PinTarget {
                channel_id: self.channel.channel_id.clone(),
                published_at: self.item.published_at.clone(),
                comment: None,
                file: None,
            };
        }
        let Some(origin) = &self.origin else {
            return PinTarget {
                channel_id: LIBRARY_CHANNEL_ID.into(),
                published_at: self.item.published_at.clone(),
                comment: None,
                file: None,
            };
        };
        let comment = match (&origin.comment_actor, &origin.comment_created_at) {
            (Some(actor), Some(created_at)) => Some(PinComment {
                actor: actor.clone(),
                created_at: created_at.clone(),
            }),
            _ => None,
        };
        let file = match &comment {
            Some(_) => origin.comment_file_hash.clone(),
            None => self.item.content_hash.clone(),
        };
        PinTarget {
            channel_id: origin.channel_id.clone(),
            published_at: origin.published_at.clone(),
            comment,
            file,
        }
    }

    /// What it endorses, or `None` when it endorses nothing:
    ///
    /// - a pin of a post names the post;
    /// - a library pin of a COMMENT names the comment;
    /// - a library pin of a comment's FILE names nothing — no subject says that honestly: the
    ///   comment's would claim its words, the post's file subject a file of the post;
    /// - a library pin of a post's file names that file of the post, by its content hash, and
    ///   nothing when it has none — no count is better than a wrong one;
    /// - a library pin with no origin names nothing: nothing was ever published.
    pub fn endorses(&self) -> Option<Endorsed> {
        let target = self.target();
        if self.channel.channel_id != LIBRARY_CHANNEL_ID {
            return Some(Endorsed::Post {
                channel_id: target.channel_id,
                published_at: target.published_at,
                attachment: None,
            });
        }
        if target.channel_id == LIBRARY_CHANNEL_ID {
            return None;
        }
        match (target.comment, target.file) {
            (Some(c), None) => Some(Endorsed::Comment {
                actor: c.actor,
                created_at: c.created_at,
            }),
            (None, Some(hash)) => Some(Endorsed::Post {
                channel_id: target.channel_id,
                published_at: target.published_at,
                attachment: Some(hash),
            }),
            (Some(_), Some(_)) | (None, None) => None,
        }
    }

    /// Every object it holds in this identity's scope.
    pub fn object_ids(&self) -> Vec<String> {
        let mut ids = vec![self.object_id.clone()];
        ids.extend(self.attachment_object_ids.iter().cloned());
        ids
    }
}

/// The kind of item a file reads as.
pub fn item_type_for_mime(mime_type: &str) -> pin_manifest::ItemType {
    use pin_manifest::ItemType;
    if mime_type.starts_with("image/") {
        ItemType::Image
    } else if mime_type.starts_with("audio/") {
        ItemType::Audio
    } else if mime_type.starts_with("video/") {
        ItemType::Video
    } else if mime_type == "text/html" {
        ItemType::App
    } else {
        ItemType::File
    }
}

/// A file of a post, kept on its own as a library item pinned at `pinned_at`.
pub fn item_from_attachment(
    att: &pin_manifest::AttachmentRef,
    pinned_at: &str,
) -> pin_manifest::ItemRef {
    pin_manifest::ItemRef {
        id: att.object_id.clone().unwrap_or_else(|| att.url.clone()),
        item_url: att.url.clone(),
        type_: item_type_for_mime(&att.mime_type),
        title: att.filename.clone().unwrap_or_default(),
        summary: None,
        published_at: pinned_at.into(),
        mime_type: att.mime_type.clone(),
        byte_size: att.byte_size,
        duration_ms: None,
        filename: att.filename.clone(),
        attachments: None,
        facets: None,
        content_hash: att.content_hash.clone(),
        edited_at: None,
    }
}

/// A file of a comment, kept on its own as a library item pinned at `pinned_at`. A comment's
/// file names no object id — that id is in the commenter's scope — so the URL stands in.
pub fn item_from_comment_file(
    att: &pin_engagement::CommentAttachment,
    pinned_at: &str,
) -> pin_manifest::ItemRef {
    pin_manifest::ItemRef {
        id: att.url.clone(),
        item_url: att.url.clone(),
        type_: item_type_for_mime(&att.mime_type),
        title: att.filename.clone().unwrap_or_default(),
        summary: None,
        published_at: pinned_at.into(),
        mime_type: att.mime_type.clone(),
        byte_size: att.byte_size,
        duration_ms: None,
        filename: att.filename.clone(),
        attachments: None,
        facets: None,
        content_hash: Some(att.content_hash.clone()),
        edited_at: None,
    }
}

/// A comment's words, kept as a library item pinned at `pinned_at`, or `None` until its
/// author has minted the object holding them: there is nothing to take custody of before
/// there is an address. Its version is its signature, which covers the words.
pub fn item_from_comment(
    comment: &pin_engagement::Endorsement,
    pinned_at: &str,
) -> Option<pin_manifest::ItemRef> {
    let url = comment.body_url.clone()?;
    let body = comment.body.clone()?;
    Some(pin_manifest::ItemRef {
        id: String::new(),
        item_url: url,
        type_: pin_manifest::ItemType::Text,
        title: String::new(),
        byte_size: body.len() as u64,
        summary: Some(body),
        published_at: pinned_at.into(),
        mime_type: "text/plain".into(),
        duration_ms: None,
        filename: None,
        attachments: None,
        facets: None,
        content_hash: Some(comment.sig.clone()),
        edited_at: None,
    })
}

/// Every pin this identity holds, with the rkey each is at, and how many listed would not
/// read. A caller that acts on absence has to refuse when that is nonzero.
pub struct Held {
    pub pins: Vec<(String, PinnedRecord)>,
    pub unreadable: usize,
}

/// Every pin the doc holds.
pub async fn read_pins(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
) -> Result<Held, String> {
    let key = pin_derive::pinned_key(app_key);
    let mut out = Held {
        pins: Vec::new(),
        unreadable: 0,
    };
    for rkey in crate::list_rkeys(doc, author_id, pin_derive::PINNED_COLLECTION).await? {
        match read_pin_at(doc, blobs, author_id, &key, &rkey).await {
            Some(pin) => out.pins.push((rkey, pin)),
            None => out.unreadable += 1,
        }
    }
    Ok(out)
}

/// The pin at `rkey`, or `None` when none is held there or it will not read.
pub(crate) async fn read_pin(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    rkey: &str,
) -> Option<PinnedRecord> {
    read_pin_at(
        doc,
        blobs,
        author_id,
        &pin_derive::pinned_key(app_key),
        rkey,
    )
    .await
}

async fn read_pin_at(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    key: &[u8; 32],
    rkey: &str,
) -> Option<PinnedRecord> {
    let raw = crate::read_record(doc, blobs, author_id, pin_derive::PINNED_COLLECTION, rkey)
        .await
        .ok()
        .flatten()?;
    let blob = String::from_utf8(raw).ok()?;
    let json = pin_crypto::decrypt(key, &blob).ok()?;
    serde_json::from_slice(&json).ok()
}

/// The pin of `target`, when one is held.
pub async fn pin_of(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    target: &PinTarget,
) -> Result<Option<(String, PinnedRecord)>, String> {
    Ok(read_pins(doc, blobs, author_id, app_key)
        .await?
        .pins
        .into_iter()
        .find(|(_, p)| &p.target() == target))
}

/// The record sealed, as it is written.
pub fn sealed(app_key: &[u8; 32], pin: &PinnedRecord) -> Result<String, String> {
    let json = serde_json::to_vec(pin).map_err(|e| format!("encode pin: {e}"))?;
    pin_crypto::encrypt(&pin_derive::pinned_key(app_key), &json)
}

/// Write a pin at its rkey.
pub async fn write_pin(
    doc: &Doc,
    author_id: AuthorId,
    app_key: &[u8; 32],
    pin: &PinnedRecord,
) -> Result<(), String> {
    crate::write_record(
        doc,
        author_id,
        pin_derive::PINNED_COLLECTION,
        &pin.rkey(),
        sealed(app_key, pin)?.into_bytes(),
    )
    .await
}

/// The pins as a client reads them: each record with its target, oldest pinned first.
pub fn view(mut pins: Vec<PinnedRecord>) -> serde_json::Value {
    pins.sort_by(|a, b| a.pinned_at.cmp(&b.pinned_at));
    serde_json::Value::Array(
        pins.into_iter()
            .map(|p| {
                let mut v = serde_json::to_value(&p).expect("a pin serializes");
                v["target"] = serde_json::to_value(p.target()).expect("a target serializes");
                v
            })
            .collect(),
    )
}

/// One `pin` endorsement this identity should hold.
struct Wanted {
    target: Endorsed,
    version: String,
    reference: Option<String>,
}

/// Make this identity's `pin` endorsements say exactly what it keeps: one for each pin that
/// endorses something whose author is not blocked, and the author's own pin on each of its
/// own posts. Every other `pin` endorsement is withdrawn — the one writer of them, so it may.
/// Answers (written, withdrawn).
///
/// Nothing is withdrawn on a pass that could not read everything a wanted endorsement comes
/// from — a pin that would not open, an owned manifest held and not opening, a block list
/// that would not read — since an absence it could not read is not one it may act on.
///
/// A public post's endorsement names its author as the reference, which makes it
/// navigable; nothing else carries one, or it would give the channel away.
pub(crate) async fn reconcile_endorsements(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    now: &str,
) -> (usize, usize) {
    use std::collections::BTreeMap;
    let kind = pin_engagement::KIND_PIN;
    let mut settled = true;
    let mut wanted: BTreeMap<String, Wanted> = BTreeMap::new();

    let blocked = match crate::moderation::read_moderation(doc, blobs, author_id).await {
        Ok(m) => Some(m.blocked),
        Err(_) => {
            settled = false;
            None
        }
    };

    match read_pins(doc, blobs, author_id, app_key).await {
        Ok(held) => {
            settled &= held.unreadable == 0;
            for (_, pin) in held.pins {
                let Some(target) = pin.endorses() else {
                    continue;
                };
                let (author, public) = match &target {
                    Endorsed::Comment { actor, .. } => (Some(actor.clone()), false),
                    Endorsed::Post { channel_id, .. } => {
                        let known = crate::sightings::known_channel(
                            doc, blobs, author_id, app_key, channel_id,
                        )
                        .await;
                        let public = known.as_ref().is_some_and(|k| {
                            k.visibility == Some(pin_manifest::ChannelVisibility::Public)
                        });
                        (known.and_then(|k| k.author), public)
                    }
                };
                // An author not known cannot be told blocked; the pin stands as it is.
                if let (Some(blocked), Some(author)) = (&blocked, &author) {
                    if blocked.contains_key(author) {
                        continue;
                    }
                }
                wanted.insert(
                    crate::gesture::endorse_rkey(kind, &target),
                    Wanted {
                        version: pin.item.content_hash.clone().unwrap_or_default(),
                        reference: author.filter(|_| public),
                        target,
                    },
                );
            }
        }
        Err(_) => settled = false,
    }

    match crate::settings::read(doc, blobs, author_id, app_key).await {
        Ok(Some(settings)) => {
            let own_did = crate::own_did(app_key);
            for owned in &settings.own_channels {
                let Some(k) = pin_crypto::channel_key_from_base64(&owned.record.channel_key) else {
                    settled = false;
                    continue;
                };
                let manifest = match crate::own_manifest::read_own_manifest(
                    doc,
                    blobs,
                    author_id,
                    app_key,
                    &owned.channel_id,
                    &k,
                )
                .await
                {
                    Ok(Some(m)) => m,
                    // Nothing published yet: nothing to have pinned.
                    Ok(None) => continue,
                    Err(_) => {
                        settled = false;
                        continue;
                    }
                };
                let public = manifest.visibility == Some(pin_manifest::ChannelVisibility::Public);
                for item in &manifest.items {
                    let target = Endorsed::Post {
                        channel_id: owned.channel_id.clone(),
                        published_at: item.published_at.clone(),
                        attachment: None,
                    };
                    wanted.insert(
                        crate::gesture::endorse_rkey(kind, &target),
                        Wanted {
                            target,
                            version: item.content_hash.clone().unwrap_or_default(),
                            reference: public.then(|| own_did.clone()),
                        },
                    );
                }
            }
        }
        // Settings not loaded say nothing about which channels are this identity's.
        _ => settled = false,
    }

    let Ok(listed) = crate::list_rkeys(doc, author_id, pin_derive::ENDORSE_COLLECTION).await else {
        return (0, 0);
    };
    let held: Vec<String> = listed
        .into_iter()
        .filter(|r| pin_derive::parse_endorse_rkey(r).is_some_and(|(k, _)| k == kind))
        .collect();

    let mut written = 0;
    for (rkey, w) in &wanted {
        let current: Option<serde_json::Value> =
            crate::read_record(doc, blobs, author_id, pin_derive::ENDORSE_COLLECTION, rkey)
                .await
                .ok()
                .flatten()
                .and_then(|b| serde_json::from_slice(&b).ok());
        let Ok(Some(record)) = crate::gesture::record_for(
            app_key,
            kind,
            &w.target,
            &w.version,
            w.reference.as_deref(),
            current.as_ref(),
            now,
        ) else {
            continue;
        };
        let Ok(bytes) = serde_json::to_vec(&record) else {
            continue;
        };
        if crate::write_record(doc, author_id, pin_derive::ENDORSE_COLLECTION, rkey, bytes)
            .await
            .is_ok()
        {
            written += 1;
        }
    }

    let mut withdrawn = 0;
    if settled {
        for rkey in held.iter().filter(|r| !wanted.contains_key(*r)) {
            if crate::delete_record(doc, author_id, pin_derive::ENDORSE_COLLECTION, rkey)
                .await
                .is_ok()
            {
                withdrawn += 1;
            }
        }
    }
    (written, withdrawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(published_at: &str, content_hash: Option<&str>) -> pin_manifest::ItemRef {
        pin_manifest::ItemRef {
            id: "obj".into(),
            item_url: "sia://obj".into(),
            type_: pin_manifest::ItemType::Text,
            title: String::new(),
            summary: None,
            published_at: published_at.into(),
            mime_type: "text/plain".into(),
            byte_size: 1,
            duration_ms: None,
            filename: None,
            attachments: None,
            facets: None,
            content_hash: content_hash.map(String::from),
            edited_at: None,
        }
    }

    fn library(origin: Option<PinOrigin>, hash: Option<&str>) -> PinnedRecord {
        PinnedRecord {
            item: item("2026-11-29T00:00:00.000Z", hash),
            channel: PinnedChannel {
                author_handle: String::new(),
                channel_id: LIBRARY_CHANNEL_ID.into(),
                name: LIBRARY_CHANNEL_NAME.into(),
            },
            object_id: "obj".into(),
            attachment_object_ids: Vec::new(),
            origin,
            pinned_at: "2026-11-29T00:00:00.000Z".into(),
        }
    }

    fn origin(comment: bool, file_hash: Option<&str>) -> PinOrigin {
        PinOrigin {
            channel_id: "ch".into(),
            published_at: "2026-11-01T00:00:00.000Z".into(),
            comment_actor: comment.then(|| "did:dht:them".into()),
            comment_created_at: comment.then(|| "2026-11-02T00:00:00.000Z".into()),
            comment_file_hash: file_hash.map(String::from),
        }
    }

    #[test]
    fn a_pin_names_what_it_keeps_and_what_it_endorses() {
        let post = PinnedRecord {
            channel: PinnedChannel {
                author_handle: "did:dht:them".into(),
                channel_id: "ch".into(),
                name: "Theirs".into(),
            },
            ..library(None, Some("h"))
        };
        assert_eq!(
            post.target(),
            PinTarget {
                channel_id: "ch".into(),
                published_at: "2026-11-29T00:00:00.000Z".into(),
                comment: None,
                file: None,
            }
        );
        assert!(matches!(
            post.endorses(),
            Some(Endorsed::Post {
                attachment: None,
                ..
            })
        ));

        let file = library(Some(origin(false, None)), Some("filehash"));
        assert_eq!(file.target().file.as_deref(), Some("filehash"));
        assert_eq!(file.target().channel_id, "ch");
        assert!(matches!(
            file.endorses(),
            Some(Endorsed::Post { attachment: Some(h), .. }) if h == "filehash"
        ));
        assert_eq!(
            library(Some(origin(false, None)), None).endorses(),
            None,
            "a file with no hash has no subject"
        );

        let comment = library(Some(origin(true, None)), Some("sig"));
        assert!(comment.target().comment.is_some() && comment.target().file.is_none());
        assert!(matches!(comment.endorses(), Some(Endorsed::Comment { .. })));

        let comment_file = library(Some(origin(true, Some("fh"))), Some("fh"));
        assert_eq!(comment_file.target().file.as_deref(), Some("fh"));
        assert_eq!(
            comment_file.endorses(),
            None,
            "a comment's file endorses nothing"
        );

        let saved = library(None, Some("h"));
        assert_eq!(saved.target().channel_id, LIBRARY_CHANNEL_ID);
        assert_eq!(saved.endorses(), None);
    }

    #[test]
    fn a_pin_reads_back_with_the_names_the_frontend_writes() {
        let pin = library(Some(origin(true, Some("fh"))), Some("fh"));
        let v = serde_json::to_value(&pin).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "attachmentObjectIDs",
                "channel",
                "item",
                "objectID",
                "origin",
                "pinnedAt"
            ]
        );
        let mut origin: Vec<&str> = v["origin"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        origin.sort();
        assert_eq!(
            origin,
            [
                "channelID",
                "commentActor",
                "commentCreatedAt",
                "commentFileHash",
                "publishedAt"
            ]
        );
        let mut channel: Vec<&str> = v["channel"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        channel.sort();
        assert_eq!(channel, ["authorHandle", "channelID", "name"]);
        let target = serde_json::to_value(pin.target()).unwrap();
        let mut keys: Vec<&str> = target
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        keys.sort();
        assert_eq!(keys, ["channelID", "comment", "file", "publishedAt"]);
    }
}
