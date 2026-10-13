//! Posts that mention this identity, in the channels it reads.
//!
//! No record is published and nothing is knocked for one of these. A post's facets are
//! signed under its channel's author along with the rest of the manifest, so the post IS the
//! assertion, and every channel this identity reads is already cached in `sub/` — by the pull
//! loop, and live by channel sync. What is missing is only having NOTICED: Activity says
//! when something reached you, and a manifest says nothing about that. So each post that
//! names this identity is held here, with a receipt, the first time a pass sees it.
//!
//! One writer, and absence is positive: a mention is let go only when its channel's manifest
//! is in hand and the post is gone from it or no longer names anybody here. A channel that
//! stops being read leaves its mentions where they are — no manifest is then held to say
//! otherwise, and a mention that happened did happen.
//!
//! Cheap when nothing moved, at two grains. A fingerprint of all of `sub/`, taken from
//! entry metadata alone, skips the whole scan when nothing there has moved since the last
//! complete one — before the channels read are worked out, which costs a read per person
//! followed. Past that, a channel whose cached manifest has the content hash the last scan
//! read is not opened.

use std::collections::BTreeSet;

use pin_engagement::SubjectRef;

use crate::engagement::EngagementContext;
use crate::{read_record, SettingsView, SUB_COLLECTION};

/// What one scan did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MentionsOutcome {
    /// Channels whose manifest was opened and read.
    pub scanned: usize,
    /// Channels passed over because their manifest had not moved since the last scan.
    pub skipped: usize,
    /// Mentions taken in this pass.
    pub held: usize,
    /// Mentions let go: the post is gone or no longer names anybody here.
    pub released: usize,
}

/// The scan mark's prefix, so a change to what a scan reads can make every channel be read
/// again rather than trusting marks it did not write.
const SCAN_EPOCH: &str = "v1";

/// The posts in one manifest that mention `own_did`, by their mention key, with what locates
/// each post.
fn mentions_in(
    manifest: &pin_manifest::ChannelManifest,
    channel_id: &str,
    author: &str,
    own_did: &str,
) -> Vec<(String, SubjectRef)> {
    manifest
        .items
        .iter()
        .filter(|item| {
            item.facets.iter().flatten().any(|f| {
                f.features
                    .iter()
                    .any(|m| m.type_ == pin_engagement::FEATURE_MENTION && m.did == own_did)
            })
        })
        .map(|item| {
            let subject = pin_crypto::engagement_subject(channel_id, &item.published_at);
            (
                pin_derive::mention_rkey(channel_id, &subject, author),
                SubjectRef {
                    did_dht: author.to_string(),
                    channel_id: channel_id.to_string(),
                    published_at: Some(item.published_at.clone()),
                    attachment: None,
                },
            )
        })
        .collect()
}

/// Bring the held mentions up to date with every channel this identity reads.
pub(crate) async fn reconcile<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    now_iso: &str,
) -> MentionsOutcome {
    let mut outcome = MentionsOutcome::default();

    let Some(sweep) = sub_fingerprint(ctx).await else {
        // Nothing cached: nothing to read, and nothing to let go.
        return outcome;
    };
    let swept = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::MENTION_SWEEP_COLLECTION,
        pin_derive::MENTION_SWEEP_RKEY,
    )
    .await
    .ok()
    .flatten();
    if swept.as_deref() == Some(sweep.as_bytes()) {
        return outcome;
    }
    // Set false by anything left undone, so the fingerprint is recorded only for a scan that
    // finished — or a channel that would not read would never be tried again.
    let mut complete = true;

    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, settings).await;
    let wanted = crate::wanted_channels(settings, &reading);

    // Listed once, and only when some channel has to be read.
    let mut held: Option<Vec<String>> = None;

    for (channel_id, key_b64, author) in wanted {
        if author == own_did {
            continue;
        }
        let Some(hash) =
            crate::record_content_hash(&ctx.doc, ctx.author_id, SUB_COLLECTION, channel_id).await
        else {
            // Nothing cached yet: nothing to read, and nothing to let go.
            continue;
        };
        let mark = format!("{SCAN_EPOCH}:{hash}");
        let scanned = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_SCAN_COLLECTION,
            channel_id,
        )
        .await
        .ok()
        .flatten();
        if scanned.as_deref() == Some(mark.as_bytes()) {
            outcome.skipped += 1;
            continue;
        }

        let Some(manifest) = open(ctx, channel_id, key_b64, author).await else {
            // Unreadable this pass, so nothing about it is known: no mark, so it is read
            // again, and nothing let go, since an unread manifest says nothing is gone.
            complete = false;
            continue;
        };
        outcome.scanned += 1;

        let found = mentions_in(&manifest, channel_id, author, own_did);
        let keys: BTreeSet<&str> = found.iter().map(|(k, _)| k.as_str()).collect();

        let receipt = crate::receipts::Receipt {
            instance: ctx.instance_id.clone(),
            at: now_iso.to_string(),
            mention: true,
        };
        let mut all_written = true;
        for (rkey, post) in &found {
            let Ok(bytes) = serde_json::to_vec(post) else {
                all_written = false;
                continue;
            };
            match crate::receipts::hold(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
                bytes,
                Some(&receipt),
            )
            .await
            {
                Ok(true) => outcome.held += 1,
                Ok(false) => {}
                Err(_) => all_written = false,
            }
        }

        if held.is_none() {
            held = Some(
                crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::MENTION_COLLECTION)
                    .await
                    .unwrap_or_default(),
            );
        }
        for rkey in held.iter().flatten() {
            let Some((channel, _, _)) = pin_derive::parse_mention_rkey(rkey) else {
                continue;
            };
            if channel != channel_id || keys.contains(rkey.as_str()) {
                continue;
            }
            match crate::receipts::release(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
            )
            .await
            {
                Ok(()) => outcome.released += 1,
                Err(_) => all_written = false,
            }
        }

        // Only once everything this manifest called for has landed, or a failed write would be
        // skipped on every later pass for as long as the manifest stayed the same.
        if all_written {
            if crate::write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_SCAN_COLLECTION,
                channel_id,
                mark.into_bytes(),
            )
            .await
            .is_err()
            {
                complete = false;
            }
        } else {
            complete = false;
        }
    }

    if complete {
        let _ = crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_SWEEP_COLLECTION,
            pin_derive::MENTION_SWEEP_RKEY,
            sweep.into_bytes(),
        )
        .await;
    }
    outcome
}

/// What all of `sub/` holds, as one value: every channel with its cached manifest's content
/// hash. From entry metadata, so it reads no record. `None` when nothing is cached.
async fn sub_fingerprint<N: crate::net::Network>(ctx: &EngagementContext<N>) -> Option<String> {
    let channels = crate::list_rkeys(&ctx.doc, ctx.author_id, SUB_COLLECTION)
        .await
        .ok()?;
    if channels.is_empty() {
        return None;
    }
    let mut all = format!("{SCAN_EPOCH};");
    for channel in channels {
        let hash = crate::record_content_hash(&ctx.doc, ctx.author_id, SUB_COLLECTION, &channel)
            .await
            .unwrap_or_default();
        all.push_str(&format!("{channel}={hash};"));
    }
    Some(iroh_blobs::Hash::new(all.as_bytes()).to_string())
}

/// One cached manifest, opened with whatever this identity holds. `None` for anything that
/// will not read.
async fn open<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    key_b64: &str,
    author: &str,
) -> Option<pin_manifest::ChannelManifest> {
    let k = pin_crypto::channel_key_from_base64(key_b64)?;
    let sealed = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        SUB_COLLECTION,
        channel_id,
    )
    .await
    .ok()??;
    let blob = String::from_utf8(sealed).ok()?;
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    let (json, _) =
        crate::open_channel_object(&holdings, &k, &blob, pin_channel::Kind::Manifest, author)
            .await
            .ok()?;
    serde_json::from_str(&json).ok()
}

#[cfg(test)]
mod tests {
    use crate::testnet::{Identity, World};

    /// Whose channel it is, and its K.
    const AUTHOR: [u8; 32] = [9u8; 32];
    const K: [u8; 32] = [5u8; 32];
    const OTHER: [u8; 32] = [6u8; 32];

    /// A manifest of posts, each `(publishedAt, the did its words name, if any)`.
    fn manifest(posts: &[(&str, Option<&str>)]) -> String {
        let items: Vec<serde_json::Value> = posts
            .iter()
            .map(|(at, named)| {
                let mut item = serde_json::json!({
                    "id": format!("obj-{at}"),
                    "itemURL": format!("sia://{at}"),
                    "type": "text",
                    "title": "",
                    "summary": "@you look",
                    "publishedAt": at,
                    "mimeType": "text/plain",
                    "byteSize": 9,
                });
                if let Some(did) = named {
                    item["facets"] = serde_json::json!([{
                        "index": { "byteStart": 0, "byteEnd": 4 },
                        "features": [{ "$type": "pin.mention", "did": did }],
                    }]);
                }
                item
            })
            .collect();
        serde_json::json!({
            "version": 1,
            "name": "theirs",
            "description": "",
            "authorPubkey": "",
            "publishedAt": "2026-10-01T00:00:00.000Z",
            "items": items,
        })
        .to_string()
    }

    async fn cache(who: &Identity, k: &[u8; 32], bytes: Vec<u8>) {
        crate::write_record(
            &who.doc,
            who.author_id,
            crate::SUB_COLLECTION,
            &pin_crypto::channel_id(k),
            bytes,
        )
        .await
        .unwrap();
    }

    async fn sealed(who: &Identity, k: &[u8; 32], json: &str) {
        let sealing = pin_channel::author_sealing(&AUTHOR, k);
        let blob = pin_channel::seal(&sealing, pin_channel::Kind::Manifest, json.as_bytes())
            .expect("seal");
        cache(who, k, blob.into_bytes()).await;
    }

    async fn pass(who: &Identity, at: &str) -> super::MentionsOutcome {
        crate::engagement_once(
            &who.engagement_ctx(),
            &who.did,
            at.to_string(),
            false,
            false,
        )
        .await
        .expect("engagement pass")
        .mentions
    }

    async fn listed(who: &Identity) -> Vec<crate::activity::ActivityItem> {
        crate::activity::activity_page(&who.doc, &who.blobs, who.author_id, &who.did, 0, 10)
            .await
            .unwrap()
            .items
    }

    /// A POST THAT NAMES YOU, IN A CHANNEL YOU READ, IS HELD ONCE AND LET GO ONLY ON SIGHT.
    ///
    /// John reads two of the same author's channels. Of the first's three posts one names
    /// him: it is held and listed, unread, with where the post is. With nothing in `sub/`
    /// moved, a pass does not even look. With one channel moved, only that one is opened. A
    /// manifest that will not open lets nothing go, since an unread manifest says nothing is
    /// gone — and once the post stops naming him, it goes.
    #[tokio::test]
    async fn a_post_naming_you_is_held_once_and_let_go_only_on_sight() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let channel = pin_crypto::channel_id(&K);
        let subscription = |k: &[u8; 32]| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "channelKey": pin_crypto::channel_key_to_base64(k),
                "didDht": author,
            })
        };
        john.set_settings(serde_json::json!({
            "subscriptions": [subscription(&K), subscription(&OTHER)],
        }))
        .await;
        let naming = "2026-10-01T00:00:01.000Z";
        sealed(
            &john,
            &K,
            &manifest(&[
                (naming, Some(&john.did)),
                ("2026-10-01T00:00:02.000Z", None),
                ("2026-10-01T00:00:03.000Z", Some("did:dht:somebodyelse")),
            ]),
        )
        .await;
        sealed(
            &john,
            &OTHER,
            &manifest(&[("2026-10-01T00:00:04.000Z", None)]),
        )
        .await;

        let first = pass(&john, "2026-10-02T00:00:00.000Z").await;
        assert_eq!((first.scanned, first.held), (2, 1));
        let items = listed(&john).await;
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            (item.kind.as_str(), item.actor.as_str(), item.unread),
            ("mention", author.as_str(), true)
        );
        assert_eq!(
            item.subject,
            pin_crypto::engagement_subject(&channel, naming)
        );
        let post = item.post.as_ref().expect("where the post is");
        assert_eq!(
            (
                post.did_dht.as_str(),
                post.channel_id.as_str(),
                post.published_at.as_deref()
            ),
            (author.as_str(), channel.as_str(), Some(naming))
        );

        let idle = pass(&john, "2026-10-02T00:00:01.000Z").await;
        assert_eq!(
            idle,
            super::MentionsOutcome::default(),
            "nothing in sub/ moved, so nothing is looked at"
        );

        cache(&john, &K, b"not a channel object".to_vec()).await;
        let unreadable = pass(&john, "2026-10-02T00:00:02.000Z").await;
        assert_eq!(
            (unreadable.skipped, unreadable.scanned, unreadable.released),
            (1, 0, 0),
            "the unmoved channel is not opened, and the unreadable one lets nothing go"
        );
        assert_eq!(listed(&john).await.len(), 1);
        let retried = pass(&john, "2026-10-02T00:00:02.500Z").await;
        assert_eq!(
            retried.skipped, 1,
            "a scan that did not finish is not taken as done, so it is looked at again"
        );

        sealed(&john, &K, &manifest(&[(naming, None)])).await;
        let edited = pass(&john, "2026-10-02T00:00:03.000Z").await;
        assert_eq!(edited.released, 1, "the post no longer names him");
        assert!(listed(&john).await.is_empty());
    }
}
