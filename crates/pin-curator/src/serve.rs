//! Answer `get`: a peer asking for a pointer this identity published.
//!
//! What is handed over is what a reader would otherwise fetch for themselves — the signed
//! packet from the DHT and the sealed object from Sia — taken from what this process holds
//! because it published them (`pin_pkarr::published_packet`, `pin_channel::published_object`).
//! Both verify on their own, against the key and against the author, so serving them grants
//! nothing a reader could not have read; what it saves is the lookup and the download.
//!
//! WHAT MAY BE SERVED IS DERIVED, never registered: this identity's own did, and the
//! manifest, tallies and conversations pointers of every channel it owns that is PUBLIC and
//! advertised — the set whose association with this identity is already public, since the
//! directory names each channel with its key. Anything else is refused: a Private or Secret
//! channel's pointers (members come later), the settings locator, the rendezvous keys, any
//! key nobody here published. Derived from settings on each request, so it is right after a
//! restart and moves the moment a channel's visibility does.
//!
//! The servable check runs BEFORE anything is looked up in what is held. Asked the other way
//! round, a key this process published and may not serve would be refused after a lookup,
//! and one it never published before — and the difference in time would say which keys this
//! node publishes, which is the association a Secret channel exists to keep. Both paths read
//! settings and derive the same keys; what is left is the microseconds a held key takes to
//! be fetched from memory, accepted as the residual.
//!
//! NEVER A SUPERSEDED COPY. Each instance holds only what it published, so a device that last
//! published a channel's v4 still holds v4 after another published v5. The doc's publish
//! state syncs across this identity's devices and names the current object, so a held packet
//! naming anything else is refused — and so is one with no publish state to compare against,
//! since unknown is not current.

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
    while let Some(request) = requests.next().await {
        let key = short(&request.pointer);
        let node = short(&request.requester.to_string());
        match answer(&ctx, &request.pointer).await {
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

/// What a servable pointer is, and how to check the held packet is the current one.
struct Servable {
    /// The publish-state record naming the current object.
    rkey: String,
    /// The URL a packet for this pointer names.
    url_in: fn(&[TxtRecord]) -> Option<String>,
}

/// The reply for one pointer, or why it is refused.
pub(crate) async fn answer(ctx: &ServeContext, pointer: &str) -> Result<Served, &'static str> {
    let key = pin_pkarr::parse_key(pointer)
        .map_err(|_| "not a key")?
        .to_string();
    let servable = servable(ctx, &key).await.ok_or("not servable")?;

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
    let object = pin_channel::published_object(&key)
        .filter(|held| held.public && held.item_url == named)
        .map(|held| held.blob.into_bytes());
    let with_object = object.is_some();
    let bytes = pin_rpc::encode_pointer_reply(&pin_rpc::PointerReply { packet, object })
        .ok_or("too large")?;
    Ok(Served { bytes, with_object })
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
        });
    }
    // Every advertised public channel is derived whatever the answer, so a key that matches
    // early takes as long as one that matches nothing.
    for owned in settings.my_channels.iter().filter(|owned| {
        owned.visibility.as_deref() == Some("public") && owned.advertised != Some(false)
    }) {
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            continue;
        };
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
                found = Some(Servable { rkey, url_in });
            }
        }
    }
    found
}

/// The directory blob's URL in this identity's packet.
fn directory_url_in(records: &[TxtRecord]) -> Option<String> {
    let url = pin_pkarr::rejoin_txt(records, crate::identity::DIR_PREFIX);
    (!url.is_empty()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let reply = answer(&ctx, &key).await.expect("served");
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
        assert_eq!(answer(&ctx, &key).await, Err("superseded"));
    }

    #[tokio::test]
    async fn a_pointer_with_no_publish_state_is_refused() {
        let (_bob, ctx, keys) = owner(13).await;
        let key = hold_manifest(&keys[0], "sia://v1", true);
        assert_eq!(answer(&ctx, &key).await, Err("no publish state"));
    }

    #[tokio::test]
    async fn a_secret_or_unadvertised_channel_is_refused() {
        let (_bob, ctx, keys) = owner(14).await;
        for k in [&keys[1], &keys[2]] {
            let key = hold_manifest(k, "sia://held", false);
            current(&ctx, &manifest_rkey(k), "sia://held").await;
            assert_eq!(answer(&ctx, &key).await, Err("not servable"));
        }
    }

    #[tokio::test]
    async fn a_key_nobody_here_published_is_refused() {
        let (_bob, ctx, keys) = owner(15).await;
        current(&ctx, &manifest_rkey(&keys[0]), "sia://v1").await;
        let key = pin_channel::manifest_locator_key(&keys[0]).unwrap();
        assert_eq!(answer(&ctx, &key).await, Err("not held"));
        assert_eq!(answer(&ctx, "not a key").await, Err("not a key"));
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
            pin_rpc::decode_pointer_reply(&answer(&ctx, &key).await.unwrap().bytes).unwrap();
        assert_eq!(reply.object, None);
    }

    #[tokio::test]
    async fn this_identitys_own_packet_is_served_alone() {
        let (_bob, ctx, _) = owner(17).await;
        let seed = pin_derive::did_dht_seed(&ctx.app_key);
        let records = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, "sia://directory");
        pin_pkarr::remember_published(&pin_pkarr::build_packet(&seed, &records).unwrap());
        current(&ctx, crate::identity::DIRECTORY_RKEY, "sia://directory").await;

        let did = pin_pkarr::public_key_from_seed(&seed).unwrap();
        let reply = answer(&ctx, &format!("did:dht:{did}"))
            .await
            .expect("served");
        assert!(!reply.with_object);
        let reply = pin_rpc::decode_pointer_reply(&reply.bytes).unwrap();
        assert_eq!(reply.object, None);
        assert!(!reply.packet.is_empty());
    }
}
