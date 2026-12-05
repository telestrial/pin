//! What this identity's Sia scope holds, laid out by slab, with what each object is.
//!
//! The listing is Sia's (`pin_sia::Session::list_pinned_objects`, every object the scope
//! holds); the labels are what this Curator knows of its own objects: the posts, files and
//! images of the channels it owns, what it pins, and the snapshot. An object none of those
//! name has no label, which is not a fault — it is somebody this identity once was, or a
//! record the doc has since forgotten, still being paid for.

use std::collections::HashMap;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::Serialize;

/// One object the scope holds, and what this identity knows it as.
#[derive(Serialize)]
pub struct LabelledObject {
    #[serde(flatten)]
    pub object: pin_sia::PinnedObjectInfo,
    /// What it is, when this identity knows: `"<channel> · <post>"`, a channel's
    /// `avatar`/`cover`, or `snapshot`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Every object the scope holds, labelled.
pub async fn labelled(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    sia: &pin_sia::Session,
) -> Result<Vec<LabelledObject>, String> {
    let labels = labels(doc, blobs, author_id, app_key).await?;
    Ok(sia
        .list_pinned_objects()
        .await?
        .into_iter()
        .map(|object| {
            let label = labels.get(&object.id).cloned().or_else(|| {
                pin_derive::is_snapshot_tag(&object.metadata).then(|| "snapshot".to_string())
            });
            LabelledObject { object, label }
        })
        .collect())
}

/// What this identity calls its objects, by object id. An owned channel whose manifest
/// will not open labels nothing, rather than failing the listing.
pub(crate) async fn labels(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
) -> Result<HashMap<String, String>, String> {
    let mut labels = HashMap::new();
    let Some(settings) = crate::settings::read(doc, blobs, author_id, app_key).await? else {
        return Ok(labels);
    };
    for owned in &settings.own_channels {
        let name = &owned.record.name;
        let Some(manifest) = own_manifest(doc, blobs, author_id, app_key, owned).await else {
            continue;
        };
        for item in &manifest.items {
            let post = format!("{name} · {}", title(item));
            for att in item.attachments.iter().flatten() {
                if let Some(id) = &att.object_id {
                    let file = att.filename.as_deref().unwrap_or("file");
                    labels.insert(id.clone(), format!("{post} · {file}"));
                }
            }
            labels.insert(item.id.clone(), post);
        }
        for (kind, image) in [("avatar", &manifest.avatar), ("cover", &manifest.cover)] {
            if let Some(id) = image
                .as_ref()
                .and_then(|i| crate::pending::share_url_object_id(&i.item_url))
            {
                labels.insert(id, format!("{name} · {kind}"));
            }
        }
    }
    let pins = crate::pins::read_pins(doc, blobs, author_id, app_key).await?;
    for (_, pin) in pins.pins {
        let label = format!("{} · {}", pin.channel.name, title(&pin.item));
        for id in pin.object_ids() {
            labels.entry(id).or_insert_with(|| label.clone());
        }
    }
    Ok(labels)
}

async fn own_manifest(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    owned: &crate::settings::OwnChannel,
) -> Option<pin_manifest::ChannelManifest> {
    let k = pin_crypto::channel_key_from_base64(&owned.record.channel_key)?;
    let raw = crate::read_record(
        doc,
        blobs,
        author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        &owned.channel_id,
    )
    .await
    .ok()
    .flatten()?;
    let blob = String::from_utf8(raw).ok()?;
    let (json, _) =
        pin_channel::open_as_author(app_key, &k, &blob, pin_channel::Kind::Manifest).ok()?;
    serde_json::from_slice(&json).ok()
}

/// A post as a person would recognise it: its title, else the start of its words, else
/// its kind.
fn title(item: &pin_manifest::ItemRef) -> String {
    if !item.title.is_empty() {
        return item.title.clone();
    }
    match item.summary.as_deref().filter(|s| !s.is_empty()) {
        Some(summary) => summary.chars().take(40).collect(),
        None => format!(
            "({})",
            serde_json::to_value(&item.type_)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        ),
    }
}
