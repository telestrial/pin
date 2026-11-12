//! Answer `get`: a peer asking for a pointer this identity published.
//!
//! What is handed over is what a reader would otherwise fetch for themselves — the signed
//! packet from the DHT and the sealed object from Sia — taken from what this process holds
//! because it published them (`pin_pkarr::published_packet`, `pin_channel::published_object`).
//! Both verify on their own, against the key and against the author, so serving them grants
//! nothing a reader could not have read; what it saves is the lookup and the download.
//!
//! WHAT MAY BE SERVED IS DERIVED, never registered: this identity's own did, and the
//! manifest, tallies and conversations pointers of every channel it owns. Derived from
//! settings on each request, so it is right after a restart and moves the moment a
//! channel's visibility does. Anything else — the settings locator, the rendezvous keys,
//! any key nobody here published — is refused.
//!
//! WHO MAY BE SERVED FOLLOWS WHO CAN ALREADY KNOW. A channel that is Public or Private and
//! advertised is served to anyone: the directory names it with its key, so the association
//! is public, and what it carries is what Sia hands anyone holding the pointer — a Private
//! channel's body sealed under C, readable by nobody who is not a member, with only its head
//! readable. (The head cannot be sent alone: the author's signature on it covers the sealed
//! body's digest.) A Secret channel, or one unadvertised, keeps the association itself
//! secret, so it is served only to this identity's own instances and to standing members —
//! a requester whose node id, authenticated by the connection, is in the signed `_iroh` the
//! crawl last read of a member still seated. Unforgeable without stealing a key: the
//! connection needs the device's key, the binding the member's did key. A member removed is
//! refused at once, whatever their reach says, since standing is read at the request.
//!
//! The servable check runs BEFORE anything is looked up in what is held. Asked the other way
//! round, a key this process published and may not serve would be refused after a lookup,
//! and one it never published before — and the difference in time would say which keys this
//! node publishes, which is the association a Secret channel exists to keep. Both paths read
//! settings and derive the same keys. What is left, accepted as the residual: the
//! microseconds a held key takes to fetch from memory, and the roster read a members-only
//! key costs a requester who is not a member — which a prober already holding that
//! channel's pointer key could time.
//!
//! PACKETS FOR THE PEOPLE IT NAMES. A peer may also ask for the signed packets this identity
//! holds for some identities — what its crawl last read of them, kept on their directory
//! records — as a way to reach them without a DHT lookup. Answered only for the people this
//! identity's own published objects already name: whom it follows, and whom its public,
//! advertised channels name (mentions and reposts in its posts, commenters and who their
//! comments mention). Anybody else is simply left out of the reply. So what it hands on is
//! what it published, and a held packet never says who it crawled or looked at. Each packet
//! is its owner's signature, so passing it on vouches for nothing; the asker checks it, uses
//! it only to dial, and records the person only from their own answer.
//!
//! NEVER A SUPERSEDED COPY. Each instance holds only what it published, so a device that last
//! published a channel's v4 still holds v4 after another published v5. The doc's publish
//! state syncs across this identity's devices and names the current object, so a held packet
//! naming anything else is refused — and so is one with no publish state to compare against,
//! since unknown is not current.

use std::collections::{BTreeMap, BTreeSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use pin_pkarr::TxtRecord;

use crate::{read_published, read_settings};

/// Everything a request needs, gathered by whichever engine is serving.
pub struct ServeContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// The Sia AppKey: the settings key, the publish-state key, and this identity's did.
    pub app_key: [u8; 32],
}

/// Answer requests until the queue closes, which is when the handler feeding it goes away.
///
/// One at a time: an answer is a settings read, a few key derivations and a publish-state
/// read, so a queue does not form behind it in practice.
///
/// Every answer is logged, a refusal with why. The reason is for this log only: on the wire
/// every refusal is one reset, and a requester learns nothing from it.
pub async fn run_serve_loop(ctx: ServeContext, requests: pin_rpc::GetRequests) {
    // Who this identity's published objects name, worked out at most once a minute: a
    // settings read, a manifest per owned channel and every cached conversation, which a
    // burst of asks would otherwise pay each time.
    let mut named: Option<(n0_future::time::Instant, BTreeSet<String>)> = None;
    while let Some(request) = requests.next().await {
        let node = short(&request.requester.to_string());
        let pointer = match &request.ask {
            pin_rpc::Ask::Pointer(pointer) => pointer.clone(),
            pin_rpc::Ask::Packets(dids) => {
                let stale = named
                    .as_ref()
                    .is_none_or(|(at, _)| at.elapsed() > NAMED_FOR);
                if stale {
                    named = Some((n0_future::time::Instant::now(), named_people(&ctx).await));
                }
                let people = named.as_ref().map(|(_, n)| n).cloned().unwrap_or_default();
                let packets = answer_packets(&ctx, &people, dids).await;
                log::info!(
                    "curator get: served {} of {} packets to {node}",
                    packets.len(),
                    dids.len()
                );
                request.answer(pin_rpc::encode_packets_reply(&packets));
                continue;
            }
        };
        let pointer = &pointer;
        let key = short(pointer);
        match answer(&ctx, pointer, &request.requester.to_string()).await {
            Ok(served) => {
                log::info!(
                    "curator get: served {key} to {node}{}",
                    if served.with_object {
                        " with its object"
                    } else {
                        ", packet only"
                    }
                );
                request.answer(Some(served.bytes));
            }
            Err(why) => {
                log::info!("curator get: refused {key} to {node}: {why}");
                request.answer(None);
            }
        }
    }
}

/// How long a worked-out set of the people this identity names is used before it is worked
/// out again.
const NAMED_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// Everybody this identity's published objects name: whom it follows, and everybody its
/// public, advertised channels name — mentions and reposts in its posts, commenters on them
/// and who those comments mention. Never this identity.
///
/// Members-only and unadvertised channels are left out: who they name is not published.
/// A settings record that will not read names nobody, the direction that hands on nothing.
pub(crate) async fn named_people(ctx: &ServeContext) -> BTreeSet<String> {
    let own = crate::own_did(&ctx.app_key);
    let Ok(settings) = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await
    else {
        return BTreeSet::new();
    };
    let mut out: BTreeSet<String> = settings
        .follows
        .iter()
        .filter_map(|f| f.get("didDht").and_then(|d| d.as_str()))
        .map(str::to_string)
        .chain(settings.handle_follows.iter().cloned())
        .collect();
    let threads = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::THREAD_COLLECTION)
        .await
        .unwrap_or_default();
    for owned in &settings.my_channels {
        let listed =
            owned.visibility.as_deref() == Some("public") && owned.advertised != Some(false);
        if !listed {
            continue;
        }
        let manifest = own_manifest(ctx, &owned.channel_id, &owned.channel_key).await;
        let prefix = format!("{}:", owned.channel_id);
        let mut conversations: BTreeMap<String, pin_engagement::Conversation> = BTreeMap::new();
        for rkey in threads.iter().filter(|r| r.starts_with(&prefix)) {
            let Ok(Some(bytes)) = crate::read_record(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::THREAD_COLLECTION,
                rkey,
            )
            .await
            else {
                continue;
            };
            if let Ok(conversation) = serde_json::from_slice(&bytes) {
                conversations.insert(rkey.clone(), conversation);
            }
        }
        out.extend(
            crate::sightings::people_named(manifest.as_ref(), Some(&conversations), &own, &own)
                .into_keys(),
        );
    }
    out.remove(&own);
    out
}

/// One of this identity's own manifests, opened as its author.
async fn own_manifest(
    ctx: &ServeContext,
    channel_id: &str,
    channel_key: &str,
) -> Option<pin_manifest::ChannelManifest> {
    let k = pin_crypto::channel_key_from_base64(channel_key)?;
    let sealed = crate::read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        channel_id,
    )
    .await
    .ok()??;
    let blob = String::from_utf8(sealed).ok()?;
    let (json, _) =
        pin_channel::open_as_author(&ctx.app_key, &k, &blob, pin_channel::Kind::Manifest).ok()?;
    serde_json::from_slice(&json).ok()
}

/// The packets held for the asked identities that `named` includes, under the names asked.
/// Anybody else, and anybody named whose record carries no packet, is left out.
pub(crate) async fn answer_packets(
    ctx: &ServeContext,
    named: &BTreeSet<String>,
    dids: &[String],
) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for did in dids.iter().filter(|d| named.contains(*d)) {
        let Some(record) =
            crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, did).await
        else {
            continue;
        };
        if let Some(packet) = record.packet.as_deref().and_then(pin_crypto::b64_decode) {
            out.push((did.clone(), packet));
        }
    }
    out
}

/// The directory blob this process last published, by its did's key: the URL and the bytes
/// exactly as uploaded.
///
/// Held in memory for the reason packets are, and EXACT: the identity loop reuses a blob
/// whose fingerprint has not moved, and the fingerprint ignores `updatedAt`, so a blob
/// re-serialized after a restart would differ from the one its URL names. So the loop
/// remembers what it uploaded, and after a restart downloads its own once.
static DIRECTORIES: std::sync::Mutex<std::collections::BTreeMap<String, (String, Vec<u8>)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Remember the directory blob just published, or just read back, under `did_key`.
pub(crate) fn remember_directory(did_key: &str, url: &str, bytes: Vec<u8>) {
    if let Ok(mut held) = DIRECTORIES.lock() {
        held.insert(did_key.to_string(), (url.to_string(), bytes));
    }
}

/// The directory blob held for `did_key`, when it is the one at `url`.
pub(crate) fn held_directory(did_key: &str, url: &str) -> Option<Vec<u8>> {
    let held = DIRECTORIES.lock().ok()?;
    held.get(did_key)
        .filter(|(held_url, _)| held_url == url)
        .map(|(_, bytes)| bytes.clone())
}

/// The first eight characters of a key or node id, which is enough to tell them apart in a log.
fn short(s: &str) -> String {
    s.chars().take(8).collect()
}

/// A reply ready to write, and whether it carries the object.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Served {
    pub(crate) bytes: Vec<u8>,
    pub(crate) with_object: bool,
}

/// What a servable pointer is, how to check the held packet is the current one, and to whom.
struct Servable {
    /// The publish-state record naming the current object.
    rkey: String,
    /// The URL a packet for this pointer names.
    url_in: fn(&[TxtRecord]) -> Option<String>,
    /// `None` for anyone; the channel's id when only its members and this identity may have
    /// it.
    members_of: Option<String>,
}

/// The reply for one pointer, or why it is refused.
pub(crate) async fn answer(
    ctx: &ServeContext,
    pointer: &str,
    requester: &str,
) -> Result<Served, &'static str> {
    let key = pin_pkarr::parse_key(pointer)
        .map_err(|_| "not a key")?
        .to_string();
    let Some(servable) = servable(ctx, &key).await else {
        return deleted_marker(ctx, &key).await.ok_or("not servable");
    };
    if let Some(channel_id) = &servable.members_of {
        if !may_have(ctx, channel_id, requester).await {
            return Err("not a member");
        }
    }

    let records = pin_pkarr::published_records(&key).ok_or("not held")?;
    let named = (servable.url_in)(&records).ok_or("names no object")?;
    let published_key = pin_derive::published_key(&ctx.app_key);
    let current = read_published(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &published_key,
        &servable.rkey,
    )
    .await
    .and_then(|state| state.url)
    .ok_or("no publish state")?;
    if named != current {
        return Err("superseded");
    }

    let packet = pin_pkarr::published_packet(&key).ok_or("not held")?;
    let object = if servable.rkey == crate::identity::DIRECTORY_RKEY {
        held_directory(&key, &named)
    } else {
        pin_channel::published_object(&key)
            .filter(|held| held.item_url == named)
            .map(|held| held.blob.into_bytes())
    };
    let with_object = object.is_some();
    let bytes = pin_rpc::encode_pointer_reply(&pin_rpc::PointerReply { packet, object })
        .ok_or("too large")?;
    Ok(Served { bytes, with_object })
}

/// The deleted marker kept for a channel this identity deleted (`DELETED_MARKER_COLLECTION`),
/// as a reply: the packet alone. Public by construction, since it was on the DHT, and it
/// names nothing.
async fn deleted_marker(ctx: &ServeContext, key: &str) -> Option<Served> {
    let packet = crate::read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::DELETED_MARKER_COLLECTION,
        key,
    )
    .await
    .ok()??;
    let bytes = pin_rpc::encode_pointer_reply(&pin_rpc::PointerReply {
        packet,
        object: None,
    })?;
    Some(Served {
        bytes,
        with_object: false,
    })
}

/// Whether `key` is one this identity serves to anyone, and what it is.
async fn servable(ctx: &ServeContext, key: &str) -> Option<Servable> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await
        .ok()?;
    let mut found = None;
    let did_key = pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&ctx.app_key)).ok();
    if did_key.as_deref() == Some(key) {
        found = Some(Servable {
            rkey: crate::identity::DIRECTORY_RKEY.to_string(),
            url_in: directory_url_in,
            members_of: None,
        });
    }
    // Every owned channel is derived whatever the answer, so a key that matches early takes
    // as long as one that matches nothing.
    for owned in &settings.my_channels {
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            continue;
        };
        // Unknown visibility is members-only: guessing it open would announce a channel
        // that may be Secret.
        let listed = matches!(
            owned.visibility.as_deref(),
            Some("public") | Some("private")
        ) && owned.advertised != Some(false);
        let members_of = (!listed).then(|| owned.channel_id.clone());
        let candidates = [
            (
                pin_channel::manifest_locator_key(&k),
                pin_derive::published_channel_rkey(&owned.channel_id),
                pin_channel::manifest_url_in as fn(&[TxtRecord]) -> Option<String>,
            ),
            (
                pin_channel::tallies_locator_key(&k),
                pin_derive::published_engagement_rkey(&owned.channel_id),
                pin_channel::tallies_url_in,
            ),
            (
                pin_channel::conversations_locator_key(&k),
                pin_derive::published_conversation_rkey(&owned.channel_id),
                pin_channel::conversations_url_in,
            ),
        ];
        for (locator, rkey, url_in) in candidates {
            if found.is_none() && locator.as_deref() == Ok(key) {
                found = Some(Servable {
                    rkey,
                    url_in,
                    members_of: members_of.clone(),
                });
            }
        }
        // The member tree's pointer, to members only on every tier: it is what a member
        // climbs to the channel's key by, and nobody else has any use for it. Served as the
        // packet alone — the bands are not held here — which is the part a member was
        // otherwise waiting on the DHT for.
        if found.is_none() && pin_channel::members_locator_key(&k).as_deref() == Ok(key) {
            found = Some(Servable {
                rkey: pin_derive::published_members_rkey(&owned.channel_id),
                url_in: pin_channel::members_url_in,
                members_of: Some(owned.channel_id.clone()),
            });
        }
    }
    found
}

/// Whether `requester`, a node id the connection authenticated, may have a members-only
/// channel's pointers: one of this identity's own instances, or a device a standing member
/// lists in the `_iroh` the crawl last read of them. A roster that will not read refuses.
async fn may_have(ctx: &ServeContext, channel_id: &str, requester: &str) -> bool {
    if crate::instance::is_own_instance(&ctx.doc, ctx.author_id, requester).await {
        return true;
    }
    let Ok(roster) = crate::members::roster(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id).await
    else {
        return false;
    };
    for seat in roster.iter().filter(|s| s.removed_at.is_none()) {
        let Some(record) =
            crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, &seat.did).await
        else {
            continue;
        };
        if record.reach.iter().any(|addr| addr.node_id == requester) {
            return true;
        }
    }
    false
}

/// The directory blob's URL in this identity's packet.
fn directory_url_in(records: &[TxtRecord]) -> Option<String> {
    let url = pin_pkarr::rejoin_txt(records, crate::identity::DIR_PREFIX);
    (!url.is_empty()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node id nobody here knows.
    const STRANGER: &str = "1238ae212c14022ec58c4d4f3a8d97c88308caa7bee544a930bd9902c7d40ee1";

    /// An owner holding one public channel, one secret and one public but unadvertised,
    /// each under its own key so tests running at once never share a held pointer.
    async fn owner(seed: u8) -> (crate::testnet::Identity, ServeContext, [[u8; 32]; 3]) {
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, seed).await;
        let keys = [
            [seed; 32],
            [seed.wrapping_add(100); 32],
            [seed.wrapping_add(200); 32],
        ];
        let entry = |k: &[u8; 32], visibility: &str, advertised: Option<bool>| {
            let mut e = serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "channelKey": pin_crypto::channel_key_to_base64(k),
                "name": "A channel",
                "visibility": visibility,
            });
            if let Some(a) = advertised {
                e["advertised"] = serde_json::json!(a);
            }
            e
        };
        bob.set_settings(serde_json::json!({
            "myChannels": [
                entry(&keys[0], "public", None),
                entry(&keys[1], "secret", None),
                entry(&keys[2], "public", Some(false)),
            ],
        }))
        .await;
        let ctx = ServeContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            app_key: bob.app_key,
        };
        (bob, ctx, keys)
    }

    /// Hold a manifest pointer to `url` as a publish would, with its object, and return the key.
    fn hold_manifest(k: &[u8; 32], url: &str, public: bool) -> String {
        let seed = pin_derive::channel_locator_seed(k);
        let packet = pin_pkarr::build_packet(&seed, &pin_channel::manifest_records(url)).unwrap();
        pin_pkarr::remember_published(&packet);
        let key = pin_pkarr::public_key_from_seed(&seed).unwrap();
        pin_channel::remember_object(
            &key,
            pin_channel::HeldObject {
                channel_id: pin_crypto::channel_id(k),
                kind: pin_channel::Kind::Manifest,
                public,
                blob: format!("sealed manifest at {url}"),
                item_url: url.to_string(),
            },
        );
        key
    }

    async fn current(ctx: &ServeContext, rkey: &str, url: &str) {
        crate::write_published(
            &ctx.doc,
            ctx.author_id,
            &pin_derive::published_key(&ctx.app_key),
            rkey,
            &crate::PublishedState {
                id: "object".into(),
                url: Some(url.into()),
                older_id: None,
                fp: None,
            },
        )
        .await;
    }

    fn manifest_rkey(k: &[u8; 32]) -> String {
        pin_derive::published_channel_rkey(&pin_crypto::channel_id(k))
    }

    #[tokio::test]
    async fn a_public_manifest_is_served_with_its_object_and_verifies() {
        let (_bob, ctx, keys) = owner(11).await;
        let key = hold_manifest(&keys[0], "sia://v2", true);
        current(&ctx, &manifest_rkey(&keys[0]), "sia://v2").await;

        let reply = answer(&ctx, &key, STRANGER).await.expect("served");
        assert!(reply.with_object);
        let reply = pin_rpc::decode_pointer_reply(&reply.bytes).unwrap();
        let (records, _) = pin_pkarr::verify_relay_payload(&key, &reply.packet)
            .expect("the packet verifies against the key asked for");
        assert_eq!(
            pin_channel::manifest_url_in(&records).as_deref(),
            Some("sia://v2")
        );
        assert_eq!(
            reply.object.as_deref(),
            Some(&b"sealed manifest at sia://v2"[..])
        );
    }

    #[tokio::test]
    async fn a_copy_another_device_has_superseded_is_refused() {
        let (_bob, ctx, keys) = owner(12).await;
        let key = hold_manifest(&keys[0], "sia://v4", true);
        current(&ctx, &manifest_rkey(&keys[0]), "sia://v5").await;
        assert_eq!(answer(&ctx, &key, STRANGER).await, Err("superseded"));
    }

    #[tokio::test]
    async fn a_pointer_with_no_publish_state_is_refused() {
        let (_bob, ctx, keys) = owner(13).await;
        let key = hold_manifest(&keys[0], "sia://v1", true);
        assert_eq!(answer(&ctx, &key, STRANGER).await, Err("no publish state"));
    }

    #[tokio::test]
    async fn a_secret_or_unadvertised_channel_is_refused_to_a_stranger() {
        let (_bob, ctx, keys) = owner(14).await;
        for k in [&keys[1], &keys[2]] {
            let key = hold_manifest(k, "sia://held", false);
            current(&ctx, &manifest_rkey(k), "sia://held").await;
            assert_eq!(answer(&ctx, &key, STRANGER).await, Err("not a member"));
        }
    }

    /// Seat `did` in channel `k`, standing or removed.
    async fn seat(ctx: &ServeContext, k: &[u8; 32], id: &str, did: &str, removed: bool) {
        let mut seat = serde_json::json!({
            "id": id,
            "did": did,
            "encKey": "ZW5j",
            "leaf": 1,
            "addedAt": "2026-10-01T00:00:00.000Z",
        });
        if removed {
            seat["removedAt"] = serde_json::json!("2026-10-02T00:00:00.000Z");
        }
        crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MEMBERS_COLLECTION,
            &pin_derive::member_rkey(&pin_crypto::channel_id(k), id),
            serde_json::to_vec(&seat).unwrap(),
        )
        .await
        .unwrap();
    }

    /// Record that the crawl read `did` dialable at `node`.
    async fn reached_at(ctx: &ServeContext, did: &str, node: &str) {
        crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            did,
            serde_json::to_vec(&serde_json::json!({
                "reach": [{ "nodeID": node, "relay": "https://relay.example./" }],
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    }

    fn node(seed: u8) -> String {
        iroh::SecretKey::from_bytes(&[seed; 32])
            .public()
            .to_string()
    }

    #[tokio::test]
    async fn a_secret_channel_is_served_to_a_standing_member_by_their_crawled_node() {
        let (_bob, ctx, keys) = owner(18).await;
        let key = hold_manifest(&keys[1], "sia://secret", false);
        current(&ctx, &manifest_rkey(&keys[1]), "sia://secret").await;
        seat(&ctx, &keys[1], "seat-1", "did:dht:member", false).await;
        reached_at(&ctx, "did:dht:member", &node(1)).await;

        let served = answer(&ctx, &key, &node(1))
            .await
            .expect("served to the member");
        assert!(served.with_object, "a member is handed the object too");
        assert_eq!(answer(&ctx, &key, &node(2)).await, Err("not a member"));
    }

    #[tokio::test]
    async fn a_member_tree_pointer_is_served_to_a_standing_member_alone() {
        let (_bob, ctx, keys) = owner(24).await;
        // A public channel, so only the member rule can be what refuses the stranger.
        let k = &keys[0];
        let seed = pin_derive::members_locator_seed(k);
        let packet =
            pin_pkarr::build_packet(&seed, &pin_channel::members_records("sia://top")).unwrap();
        pin_pkarr::remember_published(&packet);
        let key = pin_pkarr::public_key_from_seed(&seed).unwrap();
        current(
            &ctx,
            &pin_derive::published_members_rkey(&pin_crypto::channel_id(k)),
            "sia://top",
        )
        .await;
        seat(&ctx, k, "seat-1", "did:dht:member", false).await;
        reached_at(&ctx, "did:dht:member", &node(3)).await;

        let served = answer(&ctx, &key, &node(3))
            .await
            .expect("served to the member");
        assert!(!served.with_object, "the packet alone");
        let reply = pin_rpc::decode_pointer_reply(&served.bytes).unwrap();
        let (records, _) = pin_pkarr::verify_relay_payload(&key, &reply.packet).unwrap();
        assert_eq!(
            pin_channel::members_url_in(&records).as_deref(),
            Some("sia://top")
        );
        assert_eq!(answer(&ctx, &key, STRANGER).await, Err("not a member"));
    }

    #[tokio::test]
    async fn a_removed_member_is_refused_whatever_their_reach_says() {
        let (_bob, ctx, keys) = owner(19).await;
        let key = hold_manifest(&keys[1], "sia://secret", false);
        current(&ctx, &manifest_rkey(&keys[1]), "sia://secret").await;
        seat(&ctx, &keys[1], "seat-1", "did:dht:gone", true).await;
        reached_at(&ctx, "did:dht:gone", &node(3)).await;
        assert_eq!(answer(&ctx, &key, &node(3)).await, Err("not a member"));
    }

    #[tokio::test]
    async fn a_secret_channel_is_served_to_this_identitys_own_devices() {
        let (_bob, ctx, keys) = owner(20).await;
        let key = hold_manifest(&keys[1], "sia://secret", false);
        current(&ctx, &manifest_rkey(&keys[1]), "sia://secret").await;
        crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::INSTANCE_COLLECTION,
            &node(4),
            serde_json::to_vec(&serde_json::json!({ "at": 1 })).unwrap(),
        )
        .await
        .unwrap();
        assert!(answer(&ctx, &key, &node(4)).await.is_ok());
    }

    #[tokio::test]
    async fn a_private_channel_is_served_to_anyone_sealed_as_sia_holds_it() {
        let (bob, ctx, _) = owner(21).await;
        let k = [121u8; 32];
        bob.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": pin_crypto::channel_id(&k),
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "name": "Private",
                "visibility": "private",
            }],
        }))
        .await;
        let key = hold_manifest(&k, "sia://private", false);
        current(&ctx, &manifest_rkey(&k), "sia://private").await;
        let served = answer(&ctx, &key, STRANGER).await.expect("served");
        assert!(served.with_object);
    }

    #[tokio::test]
    async fn a_channel_this_identity_deleted_is_answered_with_its_marker() {
        let (_bob, ctx, _) = owner(17).await;
        // Not in settings, as a deleted channel is not.
        let k = [77u8; 32];
        let key = pin_channel::manifest_locator_key(&k).unwrap();
        assert_eq!(answer(&ctx, &key, STRANGER).await, Err("not servable"));

        let packet = pin_pkarr::build_packet(
            &pin_derive::channel_locator_seed(&k),
            &pin_channel::manifest_records(pin_channel::DELETED_POINTER),
        )
        .unwrap();
        pin_pkarr::remember_published(&packet);
        crate::own_manifest::keep_deleted_marker(&ctx.doc, ctx.author_id, &key)
            .await
            .expect("kept");

        let reply = answer(&ctx, &key, STRANGER).await.expect("answered");
        assert!(!reply.with_object);
        let reply = pin_rpc::decode_pointer_reply(&reply.bytes).unwrap();
        let (records, _) = pin_pkarr::verify_relay_payload(&key, &reply.packet)
            .expect("the marker verifies against the key asked for");
        assert_eq!(
            pin_channel::manifest_url_in(&records).as_deref(),
            Some(pin_channel::DELETED_POINTER)
        );
    }

    #[tokio::test]
    async fn a_key_nobody_here_published_is_refused() {
        let (_bob, ctx, keys) = owner(15).await;
        current(&ctx, &manifest_rkey(&keys[0]), "sia://v1").await;
        let key = pin_channel::manifest_locator_key(&keys[0]).unwrap();
        assert_eq!(answer(&ctx, &key, STRANGER).await, Err("not held"));
        assert_eq!(answer(&ctx, "not a key", STRANGER).await, Err("not a key"));
    }

    #[tokio::test]
    async fn an_object_the_packet_does_not_name_is_left_off() {
        let (_bob, ctx, keys) = owner(16).await;
        let key = hold_manifest(&keys[0], "sia://old", true);
        // A newer pointer published by a keep-alive re-sign, with no upload: the object
        // held is the old one, and the packet names the new.
        let seed = pin_derive::channel_locator_seed(&keys[0]);
        std::thread::sleep(std::time::Duration::from_millis(2));
        pin_pkarr::remember_published(
            &pin_pkarr::build_packet(&seed, &pin_channel::manifest_records("sia://new")).unwrap(),
        );
        current(&ctx, &manifest_rkey(&keys[0]), "sia://new").await;

        let reply =
            pin_rpc::decode_pointer_reply(&answer(&ctx, &key, STRANGER).await.unwrap().bytes)
                .unwrap();
        assert_eq!(reply.object, None);
    }

    #[tokio::test]
    async fn this_identitys_directory_is_served_with_its_blob_when_held_for_that_url() {
        let (_bob, ctx, _) = owner(22).await;
        let seed = pin_derive::did_dht_seed(&ctx.app_key);
        let records = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, "sia://dir-2");
        pin_pkarr::remember_published(&pin_pkarr::build_packet(&seed, &records).unwrap());
        current(&ctx, crate::identity::DIRECTORY_RKEY, "sia://dir-2").await;
        let did_key = pin_pkarr::public_key_from_seed(&seed).unwrap();

        remember_directory(&did_key, "sia://dir-1", b"older".to_vec());
        let served = answer(&ctx, &did_key, STRANGER).await.expect("served");
        assert!(
            !served.with_object,
            "a blob for another URL is not the one named"
        );

        remember_directory(&did_key, "sia://dir-2", b"{\"version\":3}".to_vec());
        let served = answer(&ctx, &did_key, STRANGER).await.expect("served");
        let reply = pin_rpc::decode_pointer_reply(&served.bytes).unwrap();
        assert_eq!(reply.object.as_deref(), Some(&b"{\"version\":3}"[..]));
    }

    #[tokio::test]
    async fn this_identitys_own_packet_is_served_alone() {
        let (_bob, ctx, _) = owner(17).await;
        let seed = pin_derive::did_dht_seed(&ctx.app_key);
        let records = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, "sia://directory");
        pin_pkarr::remember_published(&pin_pkarr::build_packet(&seed, &records).unwrap());
        current(&ctx, crate::identity::DIRECTORY_RKEY, "sia://directory").await;

        let did = pin_pkarr::public_key_from_seed(&seed).unwrap();
        let reply = answer(&ctx, &format!("did:dht:{did}"), STRANGER)
            .await
            .expect("served");
        assert!(!reply.with_object);
        let reply = pin_rpc::decode_pointer_reply(&reply.bytes).unwrap();
        assert_eq!(reply.object, None);
        assert!(!reply.packet.is_empty());
    }
}

#[cfg(test)]
mod packet_tests {
    use super::*;

    fn mention(did: &str) -> serde_json::Value {
        serde_json::json!([{
            "index": { "byteStart": 0, "byteEnd": 4 },
            "features": [{ "$type": "pin.mention", "did": did }],
        }])
    }

    fn conversation(commenter: &str, naming: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "comments": [{
                "kind": "comment",
                "actor": commenter,
                "subject": "subject-1",
                "version": "v",
                "createdAt": "2026-10-01T00:00:03.000Z",
                "sig": "sig",
                "body": "@them hi",
                "facets": mention(naming),
            }],
            "updatedAt": "2026-10-01T00:00:04.000Z",
            "withheld": [],
        }))
        .unwrap()
    }

    /// ONLY THE PEOPLE ITS PUBLISHED OBJECTS NAME ARE HANDED ON.
    ///
    /// Bob follows carol and dave. His public channel's post mentions erin and reposts
    /// frank; a comment on it is gina's and mentions hank. His secret channel has ivan's
    /// comment, which nothing public names. He holds packets for all of them, for judy whom
    /// nothing names, and for himself — whom his own channel's self-follow names. Asked for
    /// everyone, he answers for the six his published objects name and nobody else.
    #[tokio::test]
    async fn packets_are_handed_on_only_for_the_people_published_objects_name() {
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 41).await;
        let public = [41u8; 32];
        let secret = [42u8; 32];
        let entry = |k: &[u8; 32], visibility: &str| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "channelKey": pin_crypto::channel_key_to_base64(k),
                "name": "A channel",
                "visibility": visibility,
            })
        };
        bob.set_settings(serde_json::json!({
            // His own public channel's self-follow names him, as creating it writes.
            "follows": [
                { "didDht": "did:dht:carol", "channelID": "theirs" },
                { "didDht": bob.did, "channelID": pin_crypto::channel_id(&public) },
            ],
            "handleFollows": ["did:dht:dave"],
            "myChannels": [entry(&public, "public"), entry(&secret, "secret")],
        }))
        .await;
        let manifest = serde_json::json!({
            "version": 1,
            "name": "A channel",
            "description": "",
            "authorPubkey": "",
            "publishedAt": "2026-10-01T00:00:00.000Z",
            "visibility": "public",
            "items": [{
                "id": "obj-1",
                "itemURL": "sia://post-1",
                "type": "text",
                "title": "",
                "summary": "@you look",
                "publishedAt": "2026-10-01T00:00:01.000Z",
                "mimeType": "text/plain",
                "byteSize": 9,
                "facets": mention("did:dht:erin"),
            }],
            "reposts": [{
                "didDht": "did:dht:frank",
                "channelID": "elsewhere",
                "publishedAt": "2026-09-01T00:00:00.000Z",
                "repostedAt": "2026-10-01T00:00:02.000Z",
            }],
        })
        .to_string();
        let sealed = pin_channel::seal(
            &pin_channel::author_sealing(&bob.app_key, &public),
            pin_channel::Kind::Manifest,
            manifest.as_bytes(),
        )
        .unwrap();
        crate::write_record(
            &bob.doc,
            bob.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &pin_crypto::channel_id(&public),
            sealed.into_bytes(),
        )
        .await
        .unwrap();
        for (k, commenter, naming) in [
            (&public, "did:dht:gina", "did:dht:hank"),
            (&secret, "did:dht:ivan", "did:dht:ivan"),
        ] {
            crate::write_record(
                &bob.doc,
                bob.author_id,
                pin_derive::THREAD_COLLECTION,
                &pin_derive::thread_rkey(&pin_crypto::channel_id(k), "subject-1"),
                conversation(commenter, naming),
            )
            .await
            .unwrap();
        }

        let everyone: Vec<String> = [
            "carol", "dave", "erin", "frank", "gina", "hank", "ivan", "judy",
        ]
        .iter()
        .map(|n| format!("did:dht:{n}"))
        .chain([bob.did.clone()])
        .collect();
        for did in &everyone {
            crate::discover::record_directory(
                &bob.doc,
                &bob.blobs,
                bob.author_id,
                &bob.app_key,
                did,
                crate::DirectoryRecord {
                    endorses: Vec::new(),
                    profile: None,
                    channels: Vec::new(),
                    reach: Vec::new(),
                    follows: Vec::new(),
                    handle_follows: Vec::new(),
                    followers: None,
                    enc_key: None,
                    url: format!("sia://{did}"),
                    epoch: 1,
                    seen_at: String::new(),
                    packet: Some(pin_crypto::b64_encode(did.as_bytes())),
                },
            )
            .await;
        }

        let ctx = ServeContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            app_key: bob.app_key,
        };
        let named = named_people(&ctx).await;
        let mut asked = everyone.clone();
        asked.push("did:dht:ghost".into());
        let answered: Vec<String> = answer_packets(&ctx, &named, &asked)
            .await
            .into_iter()
            .map(|(did, packet)| {
                assert_eq!(packet, did.as_bytes(), "each under its own name");
                did
            })
            .collect();
        assert_eq!(
            answered,
            ["carol", "dave", "erin", "frank", "gina", "hank"]
                .iter()
                .map(|n| format!("did:dht:{n}"))
                .collect::<Vec<_>>()
        );
    }
}
