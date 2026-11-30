//! An owned channel's manifest, committed as one step.
//!
//! A commit seals the manifest as its author, uploads it and points the channel's locator at
//! it, then records three things in the doc: the publish state the keep-alive re-signs the
//! pointer from, the sealed blob the screen and the channel-doc loop read, and — by
//! reclaiming it — the generation two publishes back. Then it ASKS delivery, which points
//! anybody a post mentions at it. One function for every writer of an owned manifest, the
//! frontend's publishes and repack's rewrites alike, so none of them can leave the publish
//! state naming an object the locator no longer does.
//!
//! THE `conversations` FLAG IS SET HERE AND NOWHERE ELSE, from whether the channel's
//! conversations have been published (their publish state), whatever the caller's copy of
//! the manifest says. A reader skips the conversations pointer when the flag is absent. The
//! engagement pass recommits a manifest the first time it publishes that channel's
//! conversations, which is what puts the flag there. A frontend commit that read an older
//! copy cannot take the flag away, since the commit sets it again; the one gap is a frontend
//! commit whose publish-state read raced the engagement pass's first publish, which leaves
//! the flag off until the channel's next commit.
//!
//! KEEP-TWO. A pkarr publish takes seconds to propagate, and a browser reading through the
//! public relays is handed the previous pointer for minutes, so the object a commit
//! supersedes stays alive as the grace generation and only the one before it is reclaimed.

use std::sync::Arc;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};

use crate::{read_published, write_published, write_record, PublishedState};

/// Where an owned channel's manifest is recorded, keyed by channelID. The frontend reads it
/// under the same name (`lib/channelLocator.ts`).
pub(crate) const OWN_MANIFEST_COLLECTION: &str = "channel";

/// Everything a commit needs, from whichever engine is running it.
pub struct OwnManifestContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    pub app_key: [u8; 32],
    /// A connected Sia session: the upload, and the reclaim.
    pub sia: Arc<pin_sia::Session>,
    pub asks: crate::Asks,
}

/// Every post and attachment subject in the channels this identity owns, mapped to the
/// channel it is in.
///
/// Built by opening each owned manifest as its author, at whatever epoch it was sealed — a
/// members-only manifest carries no read key. A subject is a hash, so recomputing it over
/// the manifest is the only way to recognise one; that is also what keeps an unlisted
/// channel's subjects unrecognisable to anybody without K. A channel with no recorded
/// manifest, or one that will not open, contributes nothing.
pub(crate) async fn owned_post_subjects(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    settings: &crate::SettingsView,
) -> std::collections::HashMap<String, String> {
    let mut table = std::collections::HashMap::new();
    for owned in &settings.my_channels {
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            continue;
        };
        let Ok(Some(sealed)) = crate::read_record(
            doc,
            blobs,
            author_id,
            OWN_MANIFEST_COLLECTION,
            &owned.channel_id,
        )
        .await
        else {
            continue;
        };
        let Ok(blob) = String::from_utf8(sealed) else {
            continue;
        };
        // Through the channel's own open, which reads the head, and never a raw decrypt: the
        // record is the published object, and only `pin_channel` knows its layout.
        let Ok((json, _)) =
            pin_channel::open_as_author(app_key, &k, &blob, pin_channel::Kind::Manifest)
        else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<pin_manifest::ChannelManifest>(&json) else {
            continue;
        };
        for item in &manifest.items {
            table.insert(
                pin_crypto::engagement_subject(&owned.channel_id, &item.published_at),
                owned.channel_id.clone(),
            );
            for att in item.attachments.iter().flatten() {
                // An attachment with no content hash has no identity, so no subject. Its
                // count is simply absent, which is better than one attached to the wrong
                // file.
                if let Some(hash) = &att.content_hash {
                    table.insert(
                        pin_crypto::attachment_subject(&owned.channel_id, &item.published_at, hash),
                        owned.channel_id.clone(),
                    );
                }
            }
        }
    }
    table
}

/// One owned channel's manifest, opened as its author at whatever epoch it was sealed.
/// `Ok(None)` when no manifest is recorded — the channel has published nothing — and an
/// ERROR when one is recorded and will not open, which a caller acting on what the manifest
/// does not say has to refuse.
pub(crate) async fn read_own_manifest(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    channel_id: &str,
    k: &[u8; 32],
) -> Result<Option<pin_manifest::ChannelManifest>, String> {
    let Some(sealed) =
        crate::read_record(doc, blobs, author_id, OWN_MANIFEST_COLLECTION, channel_id).await?
    else {
        return Ok(None);
    };
    let blob = String::from_utf8(sealed).map_err(|e| format!("{channel_id}: {e}"))?;
    let (json, _) = pin_channel::open_as_author(app_key, k, &blob, pin_channel::Kind::Manifest)
        .map_err(|e| format!("{channel_id}: {e}"))?;
    serde_json::from_slice(&json)
        .map(Some)
        .map_err(|e| format!("{channel_id}: {e}"))
}

/// What publishing object `id` at `url` makes of the publish state `prev`, and the
/// generation it frees, if any.
///
/// The superseded object becomes the grace generation; the one before it is freed. A commit
/// that names the object already current — nothing new was uploaded — moves nothing and
/// frees nothing, and nothing is ever freed that the new state still names.
pub(crate) fn after_publish(
    prev: Option<&PublishedState>,
    id: &str,
    url: &str,
) -> (PublishedState, Option<String>) {
    let older_id = match prev {
        Some(p) if p.id != id => Some(p.id.clone()),
        Some(p) => p.older_id.clone(),
        None => None,
    };
    let reclaim = prev.and_then(|p| p.older_id.clone()).filter(|old| {
        old != id && Some(old) != prev.map(|p| &p.id) && Some(old) != older_id.as_ref()
    });
    (
        PublishedState {
            id: id.to_string(),
            url: Some(url.to_string()),
            older_id,
            fp: None,
        },
        reclaim,
    )
}

/// `after_publish` over JSON, for the integration tier's fake, which publishes into a fake
/// world and applies this rule to its map: `{"state": …, "reclaim": id | null}`.
pub fn after_publish_json(prev_json: Option<&str>, id: &str, url: &str) -> Result<String, String> {
    let prev = prev_json
        .map(serde_json::from_str::<PublishedState>)
        .transpose()
        .map_err(|e| format!("publish state: {e}"))?;
    let (state, reclaim) = after_publish(prev.as_ref(), id, url);
    serde_json::to_string(&serde_json::json!({ "state": state, "reclaim": reclaim }))
        .map_err(|e| format!("encode: {e}"))
}

/// Commit an owned channel's manifest: upload and point, record the publish state and the
/// blob, reclaim the generation two back, and ask delivery. Done when the object and the
/// pointer are live and the doc says so.
pub async fn commit_own_manifest(
    ctx: &OwnManifestContext,
    channel_key: &[u8; 32],
    manifest_json: &str,
) -> Result<pin_channel::Published, String> {
    let channel_id = pin_crypto::channel_id(channel_key);
    let published_key = pin_derive::published_key(&ctx.app_key);
    let conversations = read_published(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &published_key,
        &pin_derive::published_conversation_rkey(&channel_id),
    )
    .await
    .is_some();
    let manifest_json = &stamp_conversations(manifest_json, conversations)?;

    let sealing = crate::manifest_sealing(
        Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        &ctx.app_key,
        channel_key,
        manifest_json,
    )
    .await?;
    let published = pin_channel::publish(&ctx.sia, &sealing, manifest_json).await?;

    let rkey = pin_derive::published_channel_rkey(&channel_id);
    let prev = read_published(&ctx.doc, &ctx.blobs, ctx.author_id, &published_key, &rkey).await;
    let (state, reclaim) = after_publish(prev.as_ref(), &published.object_id, &published.item_url);
    write_published(&ctx.doc, ctx.author_id, &published_key, &rkey, &state).await;
    // Awaited: the screen reads this, and a doc lagging the locator is the stale read it
    // exists to prevent.
    write_record(
        &ctx.doc,
        ctx.author_id,
        OWN_MANIFEST_COLLECTION,
        &channel_id,
        published.blob.clone().into_bytes(),
    )
    .await?;
    ctx.asks.deliver();

    if let Some(old) = reclaim {
        // Best-effort: the commit is done, and an object left behind is waste rather than
        // breakage.
        crate::reclaim(&ctx.sia, vec![old], &format!("manifest: {channel_id}")).await;
    }
    Ok(published)
}

/// `manifest_json` with `conversations` saying whether the channel's conversations have been
/// published: `true` when they have, absent when not. Returned unchanged when it already says
/// so, so a commit that changes nothing about the flag commits the caller's bytes.
pub fn stamp_conversations(manifest_json: &str, published: bool) -> Result<String, String> {
    let mut manifest: pin_manifest::ChannelManifest =
        serde_json::from_str(manifest_json).map_err(|e| format!("manifest: {e}"))?;
    let want = published.then_some(true);
    if manifest.conversations == want {
        return Ok(manifest_json.to_string());
    }
    manifest.conversations = want;
    serde_json::to_string(&manifest).map_err(|e| format!("encode manifest: {e}"))
}

/// Point an owned channel's manifest locator at `pin_channel::DELETED_POINTER`, and keep the
/// signed marker in the doc for this identity's instances to answer a `get` for that pointer
/// with (`crate::serve`). The marker on the DHT lapses with nobody re-signing it; the kept
/// copy is answered only to whoever asks this identity directly.
pub async fn mark_own_deleted(
    doc: &Doc,
    author_id: AuthorId,
    channel_key: &[u8; 32],
) -> Result<(), String> {
    pin_channel::mark_deleted(channel_key).await?;
    keep_deleted_marker(
        doc,
        author_id,
        &pin_channel::manifest_locator_key(channel_key)?,
    )
    .await
}

/// Keep the deleted marker this process last published under `key`.
pub(crate) async fn keep_deleted_marker(
    doc: &Doc,
    author_id: AuthorId,
    key: &str,
) -> Result<(), String> {
    let packet = pin_pkarr::published_packet(key).ok_or("no deleted marker published")?;
    crate::write_record(
        doc,
        author_id,
        pin_derive::DELETED_MARKER_COLLECTION,
        key,
        packet,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{"version":1,"name":"n","description":"","authorPubkey":"ed25519:aa","publishedAt":"2026-10-30T00:00:00.000Z","comments":true,"items":[]}"#;

    #[test]
    fn the_flag_says_whether_conversations_are_published() {
        let on = stamp_conversations(MANIFEST, true).unwrap();
        assert!(on.contains(r#""comments":true,"conversations":true,"items""#));
        // A caller's copy that predates the flag cannot take it away, and one that carries it
        // over a channel with nothing published does not keep it.
        assert_eq!(stamp_conversations(MANIFEST, false).unwrap(), MANIFEST);
        assert_eq!(stamp_conversations(&on, false).unwrap(), MANIFEST);
        // Already right: the caller's bytes, untouched.
        assert_eq!(stamp_conversations(&on, true).unwrap(), on);
    }

    fn state(id: &str, older: Option<&str>) -> PublishedState {
        PublishedState {
            id: id.into(),
            url: Some(format!("sia://{id}")),
            older_id: older.map(Into::into),
            fp: None,
        }
    }

    #[test]
    fn a_first_publish_keeps_nothing_and_frees_nothing() {
        let (next, reclaim) = after_publish(None, "a", "sia://a");
        assert_eq!(
            (next.id.as_str(), next.older_id, reclaim),
            ("a", None, None)
        );
        assert_eq!(next.url.as_deref(), Some("sia://a"));
    }

    #[test]
    fn the_superseded_object_is_kept_and_the_one_before_it_freed() {
        let (next, reclaim) = after_publish(Some(&state("b", None)), "c", "sia://c");
        assert_eq!(
            (next.id.as_str(), next.older_id.as_deref()),
            ("c", Some("b"))
        );
        assert_eq!(reclaim, None, "nothing two back yet");

        let (next, reclaim) = after_publish(Some(&state("c", Some("b"))), "d", "sia://d");
        assert_eq!(
            (next.id.as_str(), next.older_id.as_deref()),
            ("d", Some("c"))
        );
        assert_eq!(reclaim.as_deref(), Some("b"));
    }

    #[test]
    fn republishing_the_current_object_moves_and_frees_nothing() {
        let (next, reclaim) = after_publish(Some(&state("c", Some("b"))), "c", "sia://c");
        assert_eq!(
            (next.id.as_str(), next.older_id.as_deref()),
            ("c", Some("b"))
        );
        assert_eq!(reclaim, None, "b is still the grace generation");
    }

    #[test]
    fn nothing_the_new_state_names_is_freed() {
        // A state whose older generation is the object just published again.
        let (next, reclaim) = after_publish(Some(&state("c", Some("d"))), "d", "sia://d");
        assert_eq!(
            (next.id.as_str(), next.older_id.as_deref()),
            ("d", Some("c"))
        );
        assert_eq!(reclaim, None);
    }

    #[test]
    fn the_json_form_speaks_the_frontends_field_names() {
        let out: serde_json::Value = serde_json::from_str(
            &after_publish_json(Some(r#"{"id":"c","olderId":"b"}"#), "d", "sia://d").unwrap(),
        )
        .unwrap();
        assert_eq!(
            out,
            serde_json::json!({
                "state": { "id": "d", "url": "sia://d", "olderId": "c" },
                "reclaim": "b",
            })
        );
    }
}
