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
    let sealing = crate::manifest_sealing(
        Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        &ctx.app_key,
        channel_key,
        manifest_json,
    )
    .await?;
    let published = pin_channel::publish(&ctx.sia, &sealing, manifest_json).await?;

    let channel_id = pin_crypto::channel_id(channel_key);
    let published_key = pin_derive::published_key(&ctx.app_key);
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
        match ctx.sia.delete_object(&old).await {
            Ok(()) => {
                if let Err(e) = ctx.sia.prune_slabs().await {
                    log::warn!("curator manifest: {channel_id}: prune after reclaim: {e}");
                }
            }
            Err(e) => log::warn!("curator manifest: {channel_id}: reclaim {old}: {e}"),
        }
    }
    Ok(published)
}

#[cfg(test)]
mod tests {
    use super::*;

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
