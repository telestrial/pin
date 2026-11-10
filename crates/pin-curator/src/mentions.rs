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
//! A post in a channel this identity does NOT read reaches it by knock instead: its author's
//! Curator sends a POINTER to the post, and this side goes and reads the post to see whether
//! it does name us (`take_pointers`). The same records either way, so Activity cannot tell
//! which road a mention came by.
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
    /// Pointers knocked at this identity this pass.
    pub pointed: usize,
    /// Pointers whose post could not be read this pass, left to be checked again.
    pub pending: usize,
    /// Pointers settled without holding anything: the post does not name us, or its channel
    /// is not one this identity can read.
    pub dismissed: usize,
    /// Pointers naming a post by somebody this identity has blocked, dropped unread.
    pub held_back: usize,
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
    crate::open_cached_manifest(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        channel_id,
        key_b64,
        author,
    )
    .await
}

/// Whether a knock is a pointer to a post said to mention its receiver.
pub(crate) fn is_mention_knock(value: &serde_json::Value) -> bool {
    value.get("mention").is_some()
}

/// The knock that points somebody at a post of this identity's that names them — sent when
/// the post is published, and again once the mention is gone, as a hint to look again.
pub(crate) fn pointer_knock(post: &SubjectRef) -> serde_json::Value {
    serde_json::json!({ "mention": post })
}

/// What reading the post a pointer names settled.
#[derive(Debug, PartialEq, Eq)]
enum Checked {
    /// The post is there and names us.
    Names,
    /// The manifest was read and the post is not in it, or does not name us.
    DoesNot,
    /// Nothing about the post can ever be read from here: its channel is not one we hold a
    /// key for and its author does not advertise it, or its manifest will not open for us.
    Unreadable,
    /// Not read this pass. Kept, to be read again.
    Unknown,
}

/// Take the pointers knocked this pass, and check them — and on a crawling pass every
/// pointer still pending as well.
///
/// THIS COSTS A NETWORK READ PER POINTER, AT THE BIDDING OF WHOEVER KNOCKS, and nothing
/// bounds it. Left that way on purpose (John, 2026-10-11): a stranger's knock is the only
/// road a mention from a channel nobody here reads can take, and trust is what will bound
/// how much attention one gets — not a rule invented here first. The one bound in place is
/// the cadence: a pointer is read once on arrival, and after that only on a crawling pass.
pub(crate) async fn take_pointers<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    knocks: &[serde_json::Value],
    blocked: &BTreeSet<String>,
    crawl: bool,
    now_iso: &str,
    outcome: &mut MentionsOutcome,
) {
    let mut to_check: BTreeSet<String> = BTreeSet::new();
    for knock in knocks {
        let Some(post) = knock
            .get("mention")
            .and_then(|v| serde_json::from_value::<SubjectRef>(v.clone()).ok())
        else {
            continue;
        };
        let Some(at) = post.published_at.as_deref() else {
            continue;
        };
        if post.did_dht == own_did
            || !post.did_dht.starts_with("did:")
            || post.channel_id.is_empty()
        {
            continue;
        }
        // Dropped before anything is written or fetched, which makes a blocked person's
        // pointers cost nothing. The author named here is not yet checked — the post is what
        // would check it — so this cannot stop somebody pointing at a post under another
        // identity's name, only make one that names a blocked author free.
        if blocked.contains(&post.did_dht) {
            outcome.held_back += 1;
            continue;
        }
        let subject = pin_crypto::engagement_subject(&post.channel_id, at);
        let rkey = pin_derive::mention_rkey(&post.channel_id, &subject, &post.did_dht);
        let Ok(bytes) = serde_json::to_vec(&post) else {
            continue;
        };
        if crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_PENDING_COLLECTION,
            &rkey,
            bytes,
        )
        .await
        .is_ok()
        {
            outcome.pointed += 1;
            to_check.insert(rkey);
        }
    }
    if crawl {
        to_check.extend(
            crate::list_rkeys(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_PENDING_COLLECTION,
            )
            .await
            .unwrap_or_default(),
        );
    }

    let receipt = crate::receipts::Receipt {
        instance: ctx.instance_id.clone(),
        at: now_iso.to_string(),
        mention: true,
    };
    for rkey in to_check {
        let Some(post) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_PENDING_COLLECTION,
            &rkey,
        )
        .await
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<SubjectRef>(&b).ok()) else {
            continue;
        };
        let settled = match check(ctx, settings, own_did, &post).await {
            Checked::Names => {
                let Ok(bytes) = serde_json::to_vec(&post) else {
                    continue;
                };
                match crate::receipts::hold(
                    &ctx.doc,
                    &ctx.blobs,
                    ctx.author_id,
                    pin_derive::MENTION_COLLECTION,
                    &rkey,
                    bytes,
                    Some(&receipt),
                )
                .await
                {
                    Ok(wrote) => {
                        outcome.held += usize::from(wrote);
                        true
                    }
                    Err(_) => false,
                }
            }
            Checked::DoesNot => {
                // Seen, so whatever was held for it goes too: the hint that brought this was
                // as likely the author telling us the mention is gone.
                if crate::receipts::release(
                    &ctx.doc,
                    ctx.author_id,
                    pin_derive::MENTION_COLLECTION,
                    &rkey,
                )
                .await
                .is_ok()
                {
                    outcome.dismissed += 1;
                    true
                } else {
                    false
                }
            }
            // Never readable from here, so never worth asking about again. What is already
            // held is kept: this says nothing about the post.
            Checked::Unreadable => {
                outcome.dismissed += 1;
                true
            }
            Checked::Unknown => {
                outcome.pending += 1;
                false
            }
        };
        if settled {
            let _ = crate::delete_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_PENDING_COLLECTION,
                &rkey,
            )
            .await;
        }
    }
}

/// What the author's directory says about the channel a pointer names.
enum Advertised {
    Key([u8; 32]),
    /// Read now, and the channel is not in it.
    NotAdvertised,
    /// Not read now, and nothing held names it either.
    Unknown,
}

/// K for the channel a pointer names, from its author's directory: read now, else the record
/// held for them (`crate::ladder`). Only a directory read now says the channel is NOT
/// advertised, since a held one predates anything published after it.
async fn advertised_key<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    post: &SubjectRef,
) -> Advertised {
    let fresh = match crate::discover::resolve_directory(&ctx.net, &post.did_dht).await {
        Ok(found) => crate::discover::download_directory_blob(&ctx.net, &post.did_dht, &found.url)
            .await
            .ok(),
        Err(_) => None,
    };
    if let Some(directory) = fresh {
        return directory
            .get("channels")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .find(|c| c.get("channelID").and_then(|v| v.as_str()) == Some(&post.channel_id))
            .and_then(|c| c.get("key").and_then(|v| v.as_str()))
            .and_then(pin_crypto::channel_key_from_base64)
            .map_or(Advertised::NotAdvertised, Advertised::Key);
    }
    crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, &post.did_dht)
        .await
        .and_then(|held| {
            held.channels
                .into_iter()
                .find(|c| c.channel_id == post.channel_id)
        })
        .and_then(|c| pin_crypto::channel_key_from_base64(&c.key))
        .map_or(Advertised::Unknown, Advertised::Key)
}

/// Read the post a pointer names, and say whether it mentions `own_did`.
async fn check<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    post: &SubjectRef,
) -> Checked {
    let Some(at) = post.published_at.as_deref() else {
        return Checked::Unreadable;
    };
    // K from a channel this identity reads first — a members-only channel's only route —
    // then from what its author advertises.
    let held = settings
        .subscriptions
        .iter()
        .find(|s| s.channel_id == post.channel_id)
        .and_then(|s| pin_crypto::channel_key_from_base64(&s.channel_key));
    let k = match held {
        Some(k) => k,
        None => match advertised_key(ctx, post).await {
            Advertised::Key(k) => k,
            Advertised::NotAdvertised => return Checked::Unreadable,
            Advertised::Unknown => return Checked::Unknown,
        },
    };
    if pin_crypto::channel_id(&k) != post.channel_id {
        return Checked::Unreadable;
    }

    let Ok(locator) = pin_channel::manifest_locator_key(&k) else {
        return Checked::Unreadable;
    };
    // Along the ladder: the author's instances, the DHT, then a URL held for the channel. An
    // empty or unanswered pointer with nothing held is read again rather than believed,
    // since a relay that refused or could not reach the DHT answers exactly the same.
    let held =
        crate::ladder::held_manifest_url(&ctx.doc, &ctx.blobs, ctx.author_id, &post.channel_id)
            .await;
    let (url, freshness) = match crate::ladder::read_pointer(
        &ctx.net,
        &locator,
        &post.did_dht,
        false,
        pin_channel::manifest_url_in,
        held,
    )
    .await
    {
        crate::ladder::Pointer::Url { url, freshness, .. } => (url, freshness),
        // The author deleted the channel, and the post with it.
        crate::ladder::Pointer::Deleted => return Checked::DoesNot,
        crate::ladder::Pointer::Nothing(_) => return Checked::Unknown,
    };
    let Ok(bytes) = ctx.net.download(&url).await else {
        return Checked::Unknown;
    };
    let Ok(blob) = String::from_utf8(bytes) else {
        return Checked::Unreadable;
    };
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    // Checked against the author the pointer names: a head anybody holding K could have made
    // proves nothing about what the author wrote.
    let Ok((json, _)) = crate::open_channel_object(
        &holdings,
        &k,
        &blob,
        pin_channel::Kind::Manifest,
        &post.did_dht,
    )
    .await
    else {
        return Checked::Unreadable;
    };
    let Ok(manifest) = serde_json::from_str::<pin_manifest::ChannelManifest>(&json) else {
        return Checked::Unreadable;
    };
    let names = mentions_in(&manifest, &post.channel_id, &post.did_dht, own_did)
        .iter()
        .any(|(_, p)| p.published_at.as_deref() == Some(at));
    match (names, freshness) {
        (true, _) => Checked::Names,
        (false, crate::ladder::Freshness::Fresh) => Checked::DoesNot,
        // A held manifest predates anything published after it was read, so a post missing
        // from it may simply be newer.
        (false, crate::ladder::Freshness::Held) => Checked::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use crate::testnet::{Identity, World};
    use pin_engagement::SubjectRef;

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

    /// A POINTER FROM A CHANNEL YOU DO NOT READ IS CHECKED AGAINST THE POST, AND ONLY THEN HELD.
    ///
    /// The author's channels are public and advertised in their directory; john reads none of
    /// them. A pointer to a post naming him is held. One to a post that does not is dismissed.
    /// One whose channel will not resolve waits, is not read again until a crawling pass, and
    /// is held once it can be. One into a channel the author does not advertise can never be
    /// read from here, so it is dismissed. And the same pointer knocked again after the
    /// mention is gone lets it go.
    #[tokio::test]
    async fn a_pointer_is_held_only_once_the_post_is_read_and_names_you() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows(&[]).await;
        let author = crate::own_did(&AUTHOR);
        const SLOW: [u8; 32] = [7u8; 32];
        const HIDDEN: [u8; 32] = [8u8; 32];
        let advertised = |k: &[u8; 32]| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "key": pin_crypto::channel_key_to_base64(k),
                "name": "theirs",
            })
        };
        world.publish(
            &author,
            "sia://author-dir",
            serde_json::json!({
                "profile": { "$type": "dev.sia.pin.profile", "username": "author" },
                "channels": [advertised(&K), advertised(&SLOW)],
            }),
        );
        let serve = |k: &[u8; 32], url: &str, json: &str| {
            let sealing = pin_channel::author_sealing(&AUTHOR, k);
            let blob = pin_channel::seal(&sealing, pin_channel::Kind::Manifest, json.as_bytes())
                .expect("seal");
            world.put_blob(url, blob.into_bytes());
            world.put_packet(
                &pin_channel::manifest_locator_key(k).unwrap(),
                pin_channel::manifest_records(url),
            );
        };
        let naming = "2026-10-01T00:00:01.000Z";
        let other = "2026-10-01T00:00:02.000Z";
        serve(
            &K,
            "sia://m1",
            &manifest(&[(naming, Some(&john.did)), (other, None)]),
        );

        // The slow channel's pointer answers EMPTY — what a relay that could not reach the DHT
        // answers — which must read as not yet known rather than as nothing published.
        world.put_packet(
            &pin_channel::manifest_locator_key(&SLOW).unwrap(),
            Vec::new(),
        );

        let ctx = john.engagement_ctx();
        let knock = |k: &[u8; 32], at: &str| {
            let post = SubjectRef {
                did_dht: author.clone(),
                channel_id: pin_crypto::channel_id(k),
                published_at: Some(at.to_string()),
                attachment: None,
            };
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&super::pointer_knock(&post))));
        };
        let pass = |at: &'static str, crawl: bool| {
            let ctx = &ctx;
            let did = john.did.clone();
            // A knock is taken as it lands; a pointer left waiting is read again by a crawl.
            async move {
                if crawl {
                    crate::engagement_once(ctx, &did, at.to_string(), true, false).await
                } else {
                    crate::take_knocks(ctx, &did, at.to_string()).await
                }
                .expect("engagement pass")
                .mentions
            }
        };
        let pending = || async {
            crate::list_rkeys(
                &john.doc,
                john.author_id,
                pin_derive::MENTION_PENDING_COLLECTION,
            )
            .await
            .unwrap()
            .len()
        };

        knock(&K, naming);
        knock(&K, other);
        knock(&SLOW, naming);
        knock(&HIDDEN, naming);
        let first = pass("2026-10-02T00:00:00.000Z", false).await;
        assert_eq!(
            (first.pointed, first.held, first.dismissed, first.pending),
            (4, 1, 2, 1),
            "held the one naming him; dismissed the one that does not and the unadvertised \
             channel; the one that will not resolve waits",
        );
        let items = listed(&john).await;
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].kind.as_str(), items[0].actor.as_str()),
            ("mention", author.as_str())
        );
        assert_eq!(pending().await, 1);

        let quiet = pass("2026-10-02T00:00:01.000Z", false).await;
        assert_eq!(
            (quiet.pointed, quiet.pending, quiet.held),
            (0, 0, 0),
            "a waiting pointer is not read again on an ordinary pass"
        );

        serve(&SLOW, "sia://slow", &manifest(&[(naming, Some(&john.did))]));
        let crawled = pass("2026-10-02T00:00:02.000Z", true).await;
        assert_eq!(
            crawled.held, 1,
            "a crawling pass reads it again, and now it can"
        );
        assert_eq!(pending().await, 0);
        assert_eq!(listed(&john).await.len(), 2);

        serve(&K, "sia://m2", &manifest(&[(naming, None), (other, None)]));
        knock(&K, naming);
        let recalled = pass("2026-10-02T00:00:03.000Z", false).await;
        assert_eq!(recalled.dismissed, 1, "the post no longer names him");
        assert_eq!(listed(&john).await.len(), 1);
    }

    /// A POINTER INTO A CHANNEL WHOSE AUTHOR HAS GONE QUIET IS READ FROM WHAT IS HELD, and a
    /// held read only ever holds. The author's packet and the channel's pointer have both
    /// aged off; john holds their directory and the manifest's URL from earlier reads. A post
    /// naming him is held. One the held manifest does not carry, and one into a channel the
    /// held directory does not advertise, wait rather than being dismissed, since either may
    /// be newer than the read.
    #[tokio::test]
    async fn a_pointer_into_a_quiet_channel_is_read_from_what_is_held() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows(&[]).await;
        let author = crate::own_did(&AUTHOR);
        let channel = pin_crypto::channel_id(&K);
        world.publish(
            &author,
            "sia://author-dir",
            serde_json::json!({
                "channels": [{
                    "channelID": channel,
                    "key": pin_crypto::channel_key_to_base64(&K),
                    "name": "theirs",
                }],
            }),
        );
        john.hop_one(&author).await;
        let naming = "2026-10-01T00:00:01.000Z";
        let sealing = pin_channel::author_sealing(&AUTHOR, &K);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Manifest,
            manifest(&[(naming, Some(&john.did))]).as_bytes(),
        )
        .expect("seal");
        world.put_blob("sia://m1", blob.into_bytes());
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::PULL_COLLECTION,
            &channel,
            serde_json::to_vec(&serde_json::json!({"url": "sia://m1"})).unwrap(),
        )
        .await
        .unwrap();
        world.put_packet(&author, Vec::new());
        world.put_packet(&pin_channel::manifest_locator_key(&K).unwrap(), Vec::new());

        let ctx = john.engagement_ctx();
        let knock = |channel_id: &str, at: &str| {
            let post = SubjectRef {
                did_dht: author.clone(),
                channel_id: channel_id.to_string(),
                published_at: Some(at.to_string()),
                attachment: None,
            };
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&super::pointer_knock(&post))));
        };
        knock(&channel, naming);
        knock(&channel, "2026-10-01T00:00:09.000Z");
        knock(&pin_crypto::channel_id(&OTHER), naming);
        let taken = crate::take_knocks(&ctx, &john.did, "2026-10-02T00:00:00.000Z".into())
            .await
            .expect("knocks")
            .mentions;
        assert_eq!(
            (taken.pointed, taken.held, taken.dismissed, taken.pending),
            (3, 1, 0, 2),
            "held the one the held manifest names; the post it does not carry and the channel              the held directory does not advertise both wait",
        );
    }
}
