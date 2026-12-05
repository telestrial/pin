//! A network several identities share, and the docs they each keep — so a PASS can run.
//!
//! Pin's substrate decides who can see whom, and that is a property of a SEQUENCE across
//! identities: carol becomes visible to john once alice's record lands, and not before.
//! No pure function holds that. `frontier` says what ORDER a pass would take, which is a
//! different claim. So the only way to test the thing this codebase exists to get right
//! is to run real passes, over real docs, against a network they share.
//!
//! The network is faked and nothing else is. The docs are genuine in-memory iroh-docs
//! replicas, the records are written and read by the crate's own helpers, and every pass
//! under test is the one that ships. What is replaced is the two reads in `net::Network`
//! — which is the whole of what a crawl asks of the outside world.

#![cfg(test)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use iroh_docs::engine::LiveEvent;
use pin_pkarr::TxtRecord;

/// A local write of `key`, as the engine reports one.
///
/// Here rather than beside one loop's tests because SEVERAL loops filter the doc stream by
/// an allowlist, and each one's filter has to be shown to admit what it reads and refuse
/// what its own pass writes. Two spellings of "what a write looks like" would be two
/// slightly different ideas of what the loops are being shown.
pub(crate) fn wrote(key: &str) -> LiveEvent {
    let id = iroh_docs::sync::RecordIdentifier::new(
        iroh_docs::NamespaceId::from(&[1u8; 32]),
        iroh_docs::AuthorId::from(&[2u8; 32]),
        key,
    );
    // A non-empty length: `Record::new` insists a zero-length record carry the hash of the
    // empty range, and the length is nothing to do with what's under test.
    let record = iroh_docs::sync::Record::new(iroh_blobs::Hash::from([3u8; 32]), 1, 0);
    LiveEvent::InsertLocal {
        entry: iroh_docs::sync::Entry::new(id, record),
    }
}

/// A write arriving from another instance of this same identity.
pub(crate) fn synced(key: &str) -> LiveEvent {
    let LiveEvent::InsertLocal { entry } = wrote(key) else {
        unreachable!()
    };
    LiveEvent::InsertRemote {
        entry,
        from: iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap(),
        content_status: iroh_docs::ContentStatus::Complete,
    }
}

/// The node id every identity's engagement pass stamps its receipts with. One per identity
/// is all a scenario needs: a test of two instances of one identity builds the second
/// context itself.
pub const TEST_INSTANCE: &str = "test-instance";

/// What every identity in a scenario can see: published packets, and the blobs they name.
///
/// One store, shared — that is the point. Alice publishing is john becoming ABLE to read
/// her, and nothing more; whether he does is what the crawl decides.
///
/// A fake must behave neither better NOR worse than production, and worse is the dangerous
/// direction. So this models the three answers the real thing gives — published, absent,
/// and UNREACHABLE — because the crawl treats them differently and a fake that only ever
/// succeeds would delete every one of those rules from coverage.
#[derive(Default)]
pub struct World {
    packets: Mutex<HashMap<String, Vec<TxtRecord>>>,
    blobs: Mutex<HashMap<String, Vec<u8>>>,
    /// Keys whose resolve FAILS rather than answering — asleep, or the DHT not answering.
    /// Distinct from having published nothing, which is a real answer that ends the asking.
    unreachable: Mutex<Vec<String>>,
    /// Packets published but not yet propagated: what a resolve WOULD return once the
    /// store everyone reads catches up. Until then the old one is served, successfully.
    pending: Mutex<HashMap<String, Vec<TxtRecord>>>,
    /// How long every resolve takes, so a pass can be caught waiting on the network.
    resolve_delay: Mutex<std::time::Duration>,
    /// Signed packets, as a relay serves them, by key — what a live network keeps of a read.
    signed: Mutex<HashMap<String, Vec<u8>>>,
    /// Every `ask_named`, in order: whom was asked, about whom.
    pub asked: Mutex<Vec<(String, Vec<String>)>>,
    /// Keys an `ask_named` hands back a packet for.
    hinted: Mutex<Vec<String>>,
    /// Every `read_owned`, in order: the key, whose it is, and whether it asked as this
    /// identity.
    pub owned_reads: Mutex<Vec<(String, String, bool)>>,
}

impl World {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Make every resolve from now on take `delay` before it answers.
    pub fn slow_resolves(self: &Arc<Self>, delay: std::time::Duration) {
        *self.resolve_delay.lock().unwrap() = delay;
    }

    /// Publish a packet under a key, and the blob it points at.
    pub fn publish(self: &Arc<Self>, did: &str, dir_url: &str, directory: serde_json::Value) {
        let mut txt = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, dir_url);
        txt.extend(pin_pkarr::chunk_txt(crate::identity::IROH_PREFIX, ""));
        self.packets.lock().unwrap().insert(did.to_string(), txt);
        self.blobs.lock().unwrap().insert(
            dir_url.to_string(),
            serde_json::to_vec(&directory).expect("directory serializes"),
        );
    }

    /// Republish a key while readers keep being served the PREVIOUS packet.
    ///
    /// The answer a fake that models published/absent/unreachable leaves out, and the
    /// dangerous one: a stale resolve SUCCEEDS. A browser reading through the public relays
    /// is served the old pointer for minutes after a republish, and a first-responder read
    /// can stay stale indefinitely — which is the shape behind the cross-device settings
    /// wipe, where a pre-reset value was served long after the reset.
    ///
    /// The new blob lands immediately, because only the POINTER lags: Sia is
    /// content-addressed, so the object exists the moment it is uploaded. That asymmetry is
    /// exactly what the keep-2 grace generation is for — a reader holding the old pointer
    /// must still find the object it names.
    pub fn republish_lagging(
        self: &Arc<Self>,
        did: &str,
        dir_url: &str,
        directory: serde_json::Value,
    ) {
        let mut txt = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, dir_url);
        txt.extend(pin_pkarr::chunk_txt(crate::identity::IROH_PREFIX, ""));
        self.pending.lock().unwrap().insert(did.to_string(), txt);
        self.blobs.lock().unwrap().insert(
            dir_url.to_string(),
            serde_json::to_vec(&directory).expect("directory serializes"),
        );
    }

    /// Let the store catch up: what was published is now what is served.
    pub fn propagate(self: &Arc<Self>, did: &str) {
        if let Some(txt) = self.pending.lock().unwrap().remove(did) {
            self.packets.lock().unwrap().insert(did.to_string(), txt);
        }
    }

    /// Take this key off the air without unpublishing it — the network cannot answer.
    pub fn make_unreachable(self: &Arc<Self>, did: &str) {
        self.unreachable.lock().unwrap().push(did.to_string());
    }

    /// Have the next `ask_named` that names this key hand back a packet for it.
    pub fn hint(self: &Arc<Self>, did: &str) {
        self.hinted.lock().unwrap().push(did.to_string());
    }

    /// Put this key back on the air.
    pub fn make_reachable(self: &Arc<Self>, did: &str) {
        self.unreachable.lock().unwrap().retain(|d| d != did);
    }

    /// Drop the blob a packet still points at. A pointer outliving its object is a real
    /// state (grace deletion), and it reads as a failed read rather than an empty one.
    pub fn drop_blob(self: &Arc<Self>, url: &str) {
        self.blobs.lock().unwrap().remove(url);
    }

    /// Serve a packet under any key, for a pointer that is not an identity's.
    pub fn put_packet(self: &Arc<Self>, key: &str, records: Vec<TxtRecord>) {
        self.packets
            .lock()
            .unwrap()
            .insert(key.to_string(), records);
    }

    /// Keep a signed packet for a key, as a live network keeps the one it last verified.
    pub fn put_signed(self: &Arc<Self>, key: &str, payload: Vec<u8>) {
        self.signed.lock().unwrap().insert(key.to_string(), payload);
    }

    /// Serve bytes at a URL.
    pub fn put_blob(self: &Arc<Self>, url: &str, bytes: Vec<u8>) {
        self.blobs.lock().unwrap().insert(url.to_string(), bytes);
    }
}

/// One identity's view of the world. Cloned per identity; they all share the `World`.
#[derive(Clone)]
pub struct FakeNetwork {
    world: Arc<World>,
}

impl FakeNetwork {
    pub fn new(world: &Arc<World>) -> Self {
        Self {
            world: world.clone(),
        }
    }
}

impl crate::net::Network for FakeNetwork {
    async fn resolve(&self, did: &str) -> Result<Vec<TxtRecord>, String> {
        let delay = *self.world.resolve_delay.lock().unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if self
            .world
            .unreachable
            .lock()
            .unwrap()
            .iter()
            .any(|d| d == did)
        {
            return Err(format!("{did}: unreachable"));
        }
        // Nothing published is an answer, the way `LiveNetwork` gives it: empty records,
        // with an error kept for nobody answering at all.
        Ok(self
            .world
            .packets
            .lock()
            .unwrap()
            .get(did)
            .cloned()
            .unwrap_or_default())
    }

    fn seen_packet(&self, did: &str) -> Option<Vec<u8>> {
        self.world.signed.lock().unwrap().get(did).cloned()
    }

    async fn ask_named(&self, owner: &str, dids: &[String]) -> usize {
        self.world
            .asked
            .lock()
            .unwrap()
            .push((owner.to_string(), dids.to_vec()));
        let hinted = self.world.hinted.lock().unwrap();
        dids.iter().filter(|d| hinted.contains(d)).count()
    }

    fn has_hint(&self, did: &str) -> bool {
        self.world.hinted.lock().unwrap().iter().any(|d| d == did)
    }

    async fn read_owned(
        &self,
        key: &str,
        owner: &str,
        named: bool,
    ) -> Result<crate::peer::Read, String> {
        self.world
            .owned_reads
            .lock()
            .unwrap()
            .push((key.to_string(), owner.to_string(), named));
        self.resolve(key)
            .await
            .map(|records| (records, None, crate::peer::Source::NoPeers))
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        self.world
            .blobs
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| format!("{}: {url}", pin_sia::OBJECT_NOT_HELD))
    }
}

/// One identity in a scenario: a real in-memory doc, a real author, and a view of the
/// shared world.
///
/// The doc is genuine iroh-docs — `Docs::memory()` over a `Minimal` endpoint, which binds
/// nothing off the machine and joins no relay. So records are written and read by the
/// crate's own helpers against the real store, and only the network is substituted.
pub struct Identity {
    pub did: String,
    pub doc: iroh_docs::api::Doc,
    pub blobs: iroh_blobs::api::Store,
    pub author_id: iroh_docs::AuthorId,
    pub app_key: [u8; 32],
    pub net: FakeNetwork,
    /// Channel docs are opened through this to publish a tally, the same as in production.
    pub docs: iroh_docs::api::DocsApi,
    // Held so the router and endpoint outlive the doc.
    _endpoint: iroh::Endpoint,
}

impl Identity {
    /// Stand one up. `seed` decides the app key, so the same seed is the same identity.
    pub async fn new(world: &Arc<World>, seed: u8) -> Self {
        use iroh_blobs::store::mem::MemStore;
        use iroh_docs::{protocol::Docs, Author, NamespaceSecret};
        use iroh_gossip::net::Gossip;

        let app_key = [seed; 32];
        let ns_seed = pin_derive::hkdf32(&app_key, pin_derive::NS_INFO);
        let author_seed = pin_derive::hkdf32(&app_key, pin_derive::AUTHOR_INFO);

        let endpoint = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .expect("bind");
        let blobs = MemStore::default();
        let gossip = Gossip::builder().spawn(endpoint.clone());
        let docs = Docs::memory()
            .spawn(endpoint.clone(), (*blobs).clone(), gossip.clone())
            .await
            .expect("docs");

        let author = Author::from_bytes(&author_seed);
        let author_id = author.id();
        docs.api().author_import(author).await.expect("author");
        let doc = docs
            .api()
            .import_namespace(iroh_docs::Capability::Write(NamespaceSecret::from_bytes(
                &ns_seed,
            )))
            .await
            .expect("namespace");

        let did = format!(
            "did:dht:{}",
            pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&app_key)).expect("did")
        );

        Self {
            did,
            doc,
            blobs: (*blobs).clone(),
            author_id,
            app_key,
            net: FakeNetwork::new(world),
            docs: docs.api().clone(),
            _endpoint: endpoint,
        }
    }

    /// This channel's K, derived from the seed so the same identity is the same channel.
    pub(crate) fn channel_key(&self) -> [u8; 32] {
        pin_derive::hkdf32(&self.app_key, b"pin:testnet-channel:v1")
    }

    /// Seed this identity's settings, given in the shape scenarios are written in —
    /// `myChannels`, `subscriptions`, `follows`, `handleFollows`, `profile`, `theme`,
    /// `dismissedInvitations` — as the records the Curator's commands write, with the doc
    /// marked restored. Replaces whatever settings were held, so a scenario that sets them
    /// twice ends with the second.
    ///
    /// A scenario's whole graph is built from these: `handle_follows` is what `edges_of`
    /// walks, so who-follows-whom needs no channels, no posts and no publishing gesture.
    /// That is the "intent in, state out" boundary — write the intent, let the loops do
    /// the rest.
    pub async fn set_settings(&self, settings: serde_json::Value) {
        use pin_derive::*;
        for collection in SETTINGS_COLLECTIONS {
            for rkey in crate::list_rkeys(&self.doc, self.author_id, collection)
                .await
                .expect("list")
            {
                crate::delete_record(&self.doc, self.author_id, collection, &rkey)
                    .await
                    .expect("clear");
            }
        }
        let at = "2026-01-01T00:00:00.000Z";
        let key = pin_derive::settings_key(&self.app_key);
        let put = |collection: &'static str, rkey: String, value: serde_json::Value| {
            let sealed =
                pin_crypto::encrypt(&key, &serde_json::to_vec(&value).unwrap()).expect("seal");
            async move {
                crate::write_record(
                    &self.doc,
                    self.author_id,
                    collection,
                    &rkey,
                    sealed.into_bytes(),
                )
                .await
                .expect("write settings")
            }
        };
        let list = |field: &str| settings[field].as_array().cloned().unwrap_or_default();
        let text = |v: &serde_json::Value, f: &str| v[f].as_str().unwrap_or("").to_string();
        for c in list("myChannels") {
            put(
                OWN_CHANNEL_COLLECTION,
                text(&c, "channelID"),
                serde_json::json!({
                    "channelKey": text(&c, "channelKey"),
                    "name": text(&c, "name"),
                    "createdAt": at,
                    // A channel whose visibility a scenario leaves out reads as members-only,
                    // the direction that announces nothing.
                    "visibility": c["visibility"].as_str().unwrap_or("secret"),
                    "showOnProfile": c["showOnProfile"].as_bool().unwrap_or(true),
                }),
            )
            .await;
        }
        for w in list("subscriptions") {
            put(
                WATCH_COLLECTION,
                text(&w, "channelID"),
                serde_json::json!({
                    "channelKey": text(&w, "channelKey"),
                    "author": text(&w, "didDht"),
                    "at": at,
                }),
            )
            .await;
        }
        for f in list("follows") {
            put(
                FOLLOW_CHANNEL_COLLECTION,
                text(&f, "channelID"),
                serde_json::json!({ "author": text(&f, "didDht"), "at": at }),
            )
            .await;
        }
        for did in list("handleFollows") {
            put(
                FOLLOW_PERSON_COLLECTION,
                did.as_str().unwrap().to_string(),
                serde_json::json!({ "at": at }),
            )
            .await;
        }
        for d in list("dismissedInvitations") {
            put(
                DISMISSED_INVITATION_COLLECTION,
                d["channelID"].as_str().unwrap().to_string(),
                serde_json::json!({ "seatID": d["seatID"], "at": at }),
            )
            .await;
        }
        if let Some(profile) = settings.get("profile").filter(|p| p.is_object()) {
            let mut profile = profile.clone();
            profile.as_object_mut().unwrap().remove("$type");
            if profile.get("updatedAt").is_none() {
                profile["updatedAt"] = serde_json::json!(at);
            }
            put(PROFILE_COLLECTION, SELF_RKEY.to_string(), profile).await;
        }
        if let Some(theme) = settings.get("theme").and_then(|t| t.as_str()) {
            put(
                PREFERENCES_COLLECTION,
                SELF_RKEY.to_string(),
                serde_json::json!({ "theme": theme }),
            )
            .await;
        }
        crate::write_record(
            &self.doc,
            self.author_id,
            RESTORED_COLLECTION,
            SELF_RKEY,
            serde_json::to_vec(&serde_json::json!({ "at": at })).unwrap(),
        )
        .await
        .expect("mark restored");
    }

    /// Follow these identities wholesale, which is the edge `edges_of` walks.
    pub async fn follows(&self, dids: &[&str]) {
        self.set_settings(serde_json::json!({ "handleFollows": dids }))
            .await;
    }

    /// Follow these identities wholesale AND publish one post.
    ///
    /// The post is a subject beyond the identity itself, which is what a scenario about
    /// endorsements on posts needs something to count against.
    pub async fn follows_and_publishes(&self, dids: &[&str]) {
        self.publishing(serde_json::json!({ "handleFollows": dids }))
            .await;
    }

    /// Follow one CHANNEL of somebody, AND publish one post.
    ///
    /// A different edge from the one above: a `FollowEdge` names a channel and carries its
    /// author's did, where a handle-follow names the person. Both are public, both are what
    /// `graph_actors` reads — which is the claim worth having a scenario for, since
    /// following a channel is the ordinary way to end up with somebody in your graph and it
    /// is not obvious that the PERSON is what gets crawled.
    pub async fn follows_channel_and_publishes(&self, did: &str, channel_id: &str) {
        self.publishing(serde_json::json!({
            "follows": [{
                "didDht": did,
                "channelID": channel_id,
                "name": "Their channel",
            }],
        }))
        .await;
    }

    /// Run one engagement pass and throw away what it did, standing for an identity that has
    /// run before.
    ///
    /// The first pass any identity runs folds everything it publishes once, because it has
    /// no record yet of the block list its counts were folded under. A test measuring what
    /// one ordinary pass costs starts after that. Needs a settings record, which the pass
    /// reads first.
    pub async fn has_run_before(&self) {
        crate::engagement_once(
            &self.engagement_ctx(),
            &self.did,
            "2026-09-11T00:00:00.000Z".to_string(),
            false,
            false,
        )
        .await
        .expect("settling pass");
    }

    /// Endorse every one of this identity's own posts, as the app does when publishing
    /// auto-pins what it just wrote.
    ///
    /// This is what gives a subject a record in the log — written on the first pass, which
    /// marks it touched — so without it a pass folds nothing however much has been
    /// published, and a test about what folding costs would pass by doing none of it.
    pub async fn endorses_own_posts(&self, posts: usize) {
        let channel_id = pin_crypto::channel_id(&self.channel_key());
        for i in 0..posts {
            let subject = pin_crypto::engagement_subject(
                &channel_id,
                &format!("2026-09-12T00:00:{i:02}.000Z"),
            );
            // Really signed, with this identity's own key. A hand-built record with a
            // plausible-looking signature is discarded as a forgery before it reaches the
            // log, so a fake one would leave the fold with nothing and a test about folding
            // measuring none of it.
            let record = pin_engagement::Endorsement::sign(
                &pin_derive::did_dht_seed(&self.app_key),
                "pin",
                &subject,
                "bafkreiaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "2026-09-12T00:00:00.000Z",
                None,
            )
            .expect("sign");
            crate::write_record(
                &self.doc,
                self.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey("pin", &subject),
                serde_json::to_vec(&record).expect("encode"),
            )
            .await
            .expect("endorse");
        }
    }

    /// Follow nobody, and publish a channel holding `posts` items.
    ///
    /// The item count decides how many SUBJECTS this identity owns, and a pass re-folds one
    /// per subject — so this is the lever for a test about what a pass costs as an author's
    /// back catalogue grows rather than as any one post gets popular.
    pub async fn publishes_posts(&self, posts: usize) {
        self.publishing_n(
            serde_json::json!({ "follows": [], "handleFollows": [] }),
            posts,
        )
        .await;
    }

    /// Whatever graph these settings describe, plus a channel with one post in it.
    async fn publishing(&self, settings: serde_json::Value) {
        self.publishing_n(settings, 1).await;
    }

    /// The same, with the post count as a lever.
    async fn publishing_n(&self, settings: serde_json::Value, posts: usize) {
        self.publishing_as(settings, posts, "public").await;
    }

    /// Publish one post on this identity's channel, made PRIVATE: its manifest sealed for
    /// members only, as the commit seals one.
    pub async fn publishing_private(&self, settings: serde_json::Value) {
        self.publishing_as(settings, 1, "private").await;
    }

    async fn publishing_as(&self, mut settings: serde_json::Value, posts: usize, visibility: &str) {
        let k = self.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        settings["myChannels"] = serde_json::json!([{
            "channelID": channel_id,
            "channelKey": pin_crypto::channel_key_to_base64(&k),
            "name": "A channel",
            "visibility": visibility,
        }]);
        self.set_settings(settings).await;

        // Where the commit that publishes a channel puts its manifest, sealed as its author
        // seals it, so `own_subjects` opens it exactly as it opens the app's own.
        let manifest = serde_json::json!({
            "version": 1,
            "name": "A channel",
            "description": "",
            "authorPubkey": "ed25519:testnet",
            "publishedAt": "2026-09-12T00:00:00.000Z",
            "items": (0..posts)
                .map(|i| {
                    serde_json::json!({
                        "id": format!("item-{i}"),
                        "itemURL": format!("sia://item-{i}"),
                        "type": "text",
                        "title": "",
                        // Distinct, because the engagement subject is f(channelID,
                        // publishedAt) and two items sharing a stamp would be one subject.
                        "publishedAt": format!("2026-09-12T00:00:{i:02}.000Z"),
                        "mimeType": "text/markdown",
                        "byteSize": 32,
                    })
                })
                .collect::<Vec<_>>(),
        });
        let sealed = pin_channel::seal(
            &pin_channel::author_sealing_at(
                &self.app_key,
                &k,
                pin_derive::INITIAL_EPOCH,
                visibility != "public",
            ),
            pin_channel::Kind::Manifest,
            &serde_json::to_vec(&manifest).expect("serialize"),
        )
        .expect("seal manifest");
        crate::write_record(
            &self.doc,
            self.author_id,
            "channel",
            &channel_id,
            sealed.into_bytes(),
        )
        .await
        .expect("write manifest");
    }

    /// This identity's engagement context, as the loop builds one.
    ///
    /// `sia` is a DISCONNECTED session, which is what makes an engagement pass runnable
    /// here at all. Every op on one returns "Sia is not connected" rather than panicking,
    /// and the pass's two READS already go through `net` — so the crawl half runs for real
    /// and only the publishing half declines, which is the half a fake network has nothing
    /// to say about anyway.
    pub fn engagement_ctx(&self) -> crate::EngagementContext<FakeNetwork> {
        crate::EngagementContext {
            comment_policy: Default::default(),
            doc: self.doc.clone(),
            blobs: self.blobs.clone(),
            author_id: self.author_id,
            docs: self.docs.clone(),
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            net: self.net.clone(),
            app_key: self.app_key,
            inbox: pin_rpc::new_inbox(),
            instance_id: TEST_INSTANCE.to_string(),
            fold_lock: Default::default(),
            pointer_checks: Default::default(),
            floor_lock: Default::default(),
            asks: Default::default(),
        }
    }

    /// This identity's context for the publishing loop, as the shells build one.
    ///
    /// `sia` is DISCONNECTED, same as `engagement_ctx`, and here that is more than a
    /// convenience: it means a pass can never reach the network, so what a scenario using
    /// this observes is purely the loop's own scheduling. Every reachable pass fails or
    /// reports nothing to advertise, which is exactly the cheap, repeatable pass a test of
    /// the WAIT wants either side of it.
    ///
    /// The namespace id is re-derived rather than plumbed, so it matches what the engine
    /// would have handed over for this app key.
    pub fn identity_ctx(&self) -> crate::IdentityContext {
        let ns_seed = pin_derive::hkdf32(&self.app_key, pin_derive::NS_INFO);
        let ns = iroh_docs::NamespaceSecret::from_bytes(&ns_seed);
        crate::IdentityContext {
            doc: self.doc.clone(),
            blobs: self.blobs.clone(),
            author_id: self.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: self.app_key,
            namespace_id: ns.id().to_string(),
            asks: Default::default(),
        }
    }

    /// What this identity's crawl currently holds about `did`, if anything.
    pub async fn held(&self, did: &str) -> Option<crate::DirectoryRecord> {
        let raw = crate::read_record(
            &self.doc,
            &self.blobs,
            self.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            did,
        )
        .await
        .expect("read directory record")?;
        serde_json::from_slice(&raw).ok()
    }

    /// Record somebody the way HOP ONE does — the free half, where the engagement crawl
    /// is already resolving a graph actor's packet and downloading their directory, so
    /// recording it is a parse rather than a fetch.
    ///
    /// Calls the crate's own `parse_directory` and `record_directory`, so this is the
    /// shipped path with the loop's other work left out, never a second implementation
    /// of what a record is.
    pub async fn hop_one(&self, did: &str) {
        let resolved = crate::discover::resolve_directory(&self.net, did)
            .await
            .expect("resolves");
        let raw = crate::net::Network::download(&self.net, &resolved.url)
            .await
            .expect("directory downloads");
        let blob: serde_json::Value = serde_json::from_slice(&raw).expect("directory parses");
        let record = crate::discover::parse_directory(
            &blob,
            &resolved.txt,
            &resolved.url,
            "2026-09-12T00:00:00.000Z",
        );
        crate::discover::record_directory(
            &self.doc,
            &self.blobs,
            self.author_id,
            &self.app_key,
            did,
            record,
        )
        .await;
    }

    /// Record somebody as if they had been read at `seen_iso`, with nothing published for
    /// them on the network.
    pub async fn hold_at(&self, did: &str, directory: serde_json::Value, seen_iso: &str) {
        let txt = pin_pkarr::chunk_txt(crate::identity::DIR_PREFIX, "sia://seeded");
        let record = crate::discover::parse_directory(&directory, &txt, "sia://seeded", seen_iso);
        crate::discover::record_directory(
            &self.doc,
            &self.blobs,
            self.author_id,
            &self.app_key,
            did,
            record,
        )
        .await;
    }

    /// This identity's discovery context, as the loop builds one.
    pub fn discover_ctx(&self) -> crate::DiscoverContext<FakeNetwork> {
        crate::DiscoverContext {
            doc: self.doc.clone(),
            blobs: self.blobs.clone(),
            author_id: self.author_id,
            net: self.net.clone(),
            app_key: self.app_key,
            asks: Default::default(),
        }
    }
}

/// What the engagement loop does when woken without a crawl: take what was knocked when
/// anything was, otherwise run a pass that reads nobody.
pub async fn woken(
    ctx: &crate::EngagementContext<FakeNetwork>,
    did: &str,
    at: String,
) -> Result<crate::EngagementOutcome, String> {
    if pin_rpc::queued(&ctx.inbox) > 0 {
        crate::take_knocks(ctx, did, at).await
    } else {
        crate::engagement_once(ctx, did, at, false, false).await
    }
}

#[cfg(test)]
mod probe {
    use super::*;

    /// The load-bearing unknown: a real doc, in a test, in this crate. Everything a
    /// scenario does is built on it.
    #[tokio::test]
    async fn an_identity_keeps_a_doc_it_can_read_back() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;

        crate::write_record(&me.doc, me.author_id, "probe", "x", b"hello".to_vec())
            .await
            .expect("write");
        let got = crate::read_record(&me.doc, &me.blobs, me.author_id, "probe", "x")
            .await
            .expect("read");

        assert_eq!(got.as_deref(), Some(&b"hello"[..]));
        assert!(me.did.starts_with("did:dht:"));
    }

    /// A subscription nobody reads stops the doc. iroh-docs hands each write's event to
    /// every subscriber and waits for each to take it, so once a held-but-unread stream's
    /// buffers fill, the store's worker waits forever and every write and read behind it
    /// waits too. Dropping the stream is what frees it. This is the wedge the trio run hit,
    /// with five loops each holding one and reading it only between passes.
    #[tokio::test]
    async fn an_unread_subscription_stops_the_doc_until_it_is_dropped() {
        use std::time::Duration;
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let held = me.doc.subscribe().await.expect("subscribe");

        let mut written = 0usize;
        let stuck = loop {
            let rkey = format!("r{written};");
            let write = crate::write_record(&me.doc, me.author_id, "probe", &rkey, b"x".to_vec());
            match tokio::time::timeout(Duration::from_secs(2), write).await {
                Ok(r) => {
                    r.expect("write");
                    written += 1;
                }
                Err(_) => break written,
            }
            assert!(written < 5_000, "the doc never stopped answering");
        };
        eprintln!("an unread subscription stopped the doc after {stuck} writes");

        let read = crate::read_record(&me.doc, &me.blobs, me.author_id, "probe", "r0;");
        assert!(
            tokio::time::timeout(Duration::from_secs(2), read)
                .await
                .is_err(),
            "a read went through while the worker waited on the stream"
        );

        drop(held);
        let read = crate::read_record(&me.doc, &me.blobs, me.author_id, "probe", "r0;");
        let got = tokio::time::timeout(Duration::from_secs(5), read)
            .await
            .expect("still stuck after the stream was dropped")
            .expect("read");
        assert_eq!(got.as_deref(), Some(&b"x"[..]));
    }

    /// Two identities are genuinely separate: one's records are not the other's.
    #[tokio::test]
    async fn two_identities_do_not_share_a_doc() {
        let world = World::new();
        let a = Identity::new(&world, 1).await;
        let b = Identity::new(&world, 2).await;

        crate::write_record(&a.doc, a.author_id, "probe", "x", b"mine".to_vec())
            .await
            .expect("write");

        assert_ne!(a.did, b.did);
        assert_eq!(
            crate::read_record(&b.doc, &b.blobs, b.author_id, "probe", "x")
                .await
                .expect("read"),
            None,
        );
    }
}

/// What a loop does BETWEEN passes.
///
/// Every other test in this crate calls a `*_once` and asserts on what came back, which
/// leaves the `run_*_loop` wrappers — the race between a doc wake and the cadence, the
/// settle, the dropped stream — with no coverage at all. That is the whole of what a wake
/// IS, and the identity loop's is the one that can spin: its pass writes publish state on
/// every turn, changed or not, so a wake condition that is too broad republishes to the
/// DHT as fast as the doc can report it.
///
/// A loop returns `!`, so it is driven rather than awaited: `select!` puts it and a driver
/// on one task, the driver watches the reported passes and writes to the doc, and whichever
/// finishes first ends the test. No spawn, so nothing here needs `Send` — a browser's
/// futures are not `Send` either, and this is the same code.
///
/// The cadences are set far longer than any test window, so a SECOND pass can only ever
/// have come from a wake. `settled()` is false for every pass reachable offline (nothing
/// is published, so nothing is dialable), which means these exercise the retry branch of
/// the wait; the race, the settle and the filter are the same on both branches, and only
/// the duration differs.
#[cfg(test)]
mod loops {
    use super::*;
    use std::time::Duration;

    /// Long enough that no timer in these tests can fire.
    const NEVER: Duration = Duration::from_secs(600);
    /// Short enough not to pad the suite; it only has to be non-zero to be exercised.
    const SETTLE: Duration = Duration::from_millis(10);

    /// Run the identity loop until `drive` says it is done, and give back what it reported.
    ///
    /// `drive` gets the count of passes so far, so it can wait for one without the test
    /// reaching into how reporting works.
    async fn driving<F, Fut>(me: &Identity, drive: F) -> Vec<Result<crate::IdentityOutcome, String>>
    where
        F: FnOnce(Arc<Mutex<Vec<Result<crate::IdentityOutcome, String>>>>) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        driving_asked(me, &crate::Asks::default(), drive).await
    }

    /// `driving`, with the asks the loop waits on held by the test.
    async fn driving_asked<F, Fut>(
        me: &Identity,
        asks: &crate::Asks,
        drive: F,
    ) -> Vec<Result<crate::IdentityOutcome, String>>
    where
        F: FnOnce(Arc<Mutex<Vec<Result<crate::IdentityOutcome, String>>>>) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let passes = Arc::new(Mutex::new(Vec::new()));
        let recorder = passes.clone();
        let mut ctx = me.identity_ctx();
        ctx.asks = asks.clone();
        let spinning = crate::run_identity_loop(
            ctx,
            NEVER,
            NEVER,
            SETTLE,
            || "2026-09-17T00:00:00.000Z".to_string(),
            || 1_789_000_000,
            move |outcome| recorder.lock().unwrap().push(outcome),
        );
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive(passes.clone()) => {}
        }
        let held = passes.lock().unwrap();
        held.clone()
    }

    /// Wait for at least `n` passes, or give up after `within`.
    async fn passes_reach(
        passes: &Arc<Mutex<Vec<Result<crate::IdentityOutcome, String>>>>,
        n: usize,
        within: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        while tokio::time::Instant::now() < deadline {
            if passes.lock().unwrap().len() >= n {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        passes.lock().unwrap().len() >= n
    }

    /// A pass that signs a follow asks delivery and the fold for it: the record is the loop's
    /// own write to `endorse`, which neither wakes on.
    #[tokio::test]
    async fn signing_a_follow_asks_for_delivery_and_the_fold() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        me.follows(&[alice.did.as_str()]).await;
        let asks = crate::Asks::default();
        let delivery = asks.deliver_asked();
        let fold = asks.engagement_asked();
        let (doc, blobs, author) = (me.doc.clone(), me.blobs.clone(), me.author_id);
        let follow = pin_derive::endorse_rkey(pin_engagement::KIND_FOLLOW, &alice.did);

        driving_asked(&me, &asks, |passes| async move {
            assert!(passes_reach(&passes, 1, Duration::from_secs(5)).await);
            // The pass fails at the upload, having no Sia session — after the follow is
            // signed, which is the case the ask has to survive.
            assert!(
                crate::read_record(
                    &doc,
                    &blobs,
                    author,
                    pin_derive::ENDORSE_COLLECTION,
                    &follow,
                )
                .await
                .expect("read")
                .is_some(),
                "the pass signed the follow"
            );
            tokio::time::timeout(Duration::from_secs(1), delivery.wait())
                .await
                .expect("and asked for its delivery");
            tokio::time::timeout(Duration::from_secs(1), fold.wait())
                .await
                .expect("and for the fold");
        })
        .await;
    }

    /// Delivery runs when asked, with nothing written: how a gesture made as a command is
    /// knocked without the doc.
    /// The pull loop runs when asked, with nothing written: how a membership taken reaches
    /// its key without waiting out the cadence.
    #[tokio::test]
    async fn the_pull_runs_when_asked_to_climb() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        me.follows(&[]).await;
        let asks = crate::Asks::default();
        let ctx = crate::PullContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: me.app_key,
            asks: asks.clone(),
            readers: None,
        };
        let passes = Arc::new(Mutex::new(0usize));
        let counter = passes.clone();
        let spinning = crate::run_pull_loop(ctx, NEVER, String::new, move |_| {
            *counter.lock().unwrap() += 1
        });
        let drive = async {
            let reach = |n: usize| {
                let passes = passes.clone();
                async move {
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                    while tokio::time::Instant::now() < deadline {
                        if *passes.lock().unwrap() >= n {
                            return true;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    false
                }
            };
            assert!(reach(1).await, "the loop pulls once before it waits");
            asks.climb();
            assert!(
                reach(2).await,
                "asked, it pulls rather than waiting out the cadence"
            );
        };
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive => {}
        }
    }

    /// A MOVED DIRECTORY IS TOLD TO WHOEVER FOLLOWS: the actors of follow records held
    /// about this identity as a person or about one of its channels — not a liker, not a
    /// follower of somebody else's channel — and only once a directory is published. Nobody
    /// here can be dialed, so each one told shows as unreachable.
    #[tokio::test]
    async fn a_moved_directory_is_told_to_followers_only() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let own_channel = "ownchannel000001";
        me.set_settings(serde_json::json!({
            "myChannels": [{"channelID": own_channel, "channelKey": "AAAA", "name": "mine"}],
        }))
        .await;
        for (subject, kind, actor) in [
            (me.did.as_str(), "follow", "did:dht:person-follower"),
            (own_channel, "follow", "did:dht:channel-follower"),
            (own_channel, "like", "did:dht:liker"),
            ("theirchannel0001", "follow", "did:dht:elsewhere"),
        ] {
            crate::write_record(
                &me.doc,
                me.author_id,
                pin_derive::ENGAGEMENT_LOG_COLLECTION,
                &pin_derive::engagement_log_rkey(subject, kind, actor),
                b"{}".to_vec(),
            )
            .await
            .unwrap();
        }
        let ctx = crate::DeliverContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: me.app_key,
            sia: None,
        };
        let now = "2026-10-26T00:00:00.000Z";
        let out = crate::deliver_once(&ctx, &me.did, now).await.unwrap();
        assert_eq!(
            out.moved + out.moved_unreachable,
            0,
            "nothing published yet"
        );

        crate::write_published(
            &me.doc,
            me.author_id,
            &pin_derive::published_key(&me.app_key),
            crate::identity::DIRECTORY_RKEY,
            &crate::PublishedState {
                id: "dir".into(),
                url: Some("sia://dir-1".into()),
                older_id: None,
                fp: None,
            },
        )
        .await;
        let out = crate::deliver_once(&ctx, &me.did, now).await.unwrap();
        assert_eq!(
            out.moved_unreachable, 2,
            "the person follower and the channel follower"
        );
    }

    #[tokio::test]
    async fn delivery_runs_when_asked() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        me.follows(&[]).await;
        let endpoint = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .expect("bind");
        let ctx = crate::DeliverContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            endpoint,
            app_key: me.app_key,
            sia: None,
        };
        let asks = crate::Asks::default();
        let passes = Arc::new(Mutex::new(0usize));
        let counter = passes.clone();
        let spinning = crate::run_deliver_loop(
            ctx,
            asks.deliver_asked(),
            me.did.clone(),
            NEVER,
            NEVER,
            SETTLE,
            || "2026-10-18T00:00:00.000Z".to_string(),
            move |_| *counter.lock().unwrap() += 1,
        );
        let drive = async {
            let reach = |n: usize| {
                let passes = passes.clone();
                async move {
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                    while tokio::time::Instant::now() < deadline {
                        if *passes.lock().unwrap() >= n {
                            return true;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    false
                }
            };
            assert!(reach(1).await, "the loop delivers once before it waits");
            asks.deliver();
            assert!(
                reach(2).await,
                "asked, it delivers rather than waiting out the cadence"
            );
        };
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive => {}
        }
    }

    /// A command asking for the directory wakes the publisher with nothing written, which
    /// is how a gesture made as a command reaches the directory without the doc.
    #[tokio::test]
    async fn being_asked_wakes_a_second_pass() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let asks = crate::Asks::default();
        let asker = asks.clone();

        driving_asked(&me, &asks, |passes| async move {
            assert!(passes_reach(&passes, 1, Duration::from_secs(5)).await);
            asker.publish_directory();
            assert!(
                passes_reach(&passes, 2, Duration::from_secs(5)).await,
                "asked, it publishes rather than waiting out the cadence",
            );
        })
        .await;
    }

    #[tokio::test]
    async fn a_write_to_the_directory_sources_wakes_a_second_pass() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let doc = me.doc.clone();
        let author = me.author_id;

        let reported = driving(&me, |passes| async move {
            assert!(
                passes_reach(&passes, 1, Duration::from_secs(5)).await,
                "the loop publishes once before it ever waits",
            );

            // The engagement loop moving this identity's follower count is a person-tally
            // write. The cadence is ten minutes away, so a second pass can only have come
            // from the doc.
            crate::write_record(
                &doc,
                author,
                pin_derive::PERSON_TALLY_COLLECTION,
                "self",
                b"x".to_vec(),
            )
            .await
            .expect("write person tally");

            assert!(
                passes_reach(&passes, 2, Duration::from_secs(5)).await,
                "a person-tally write wakes the publisher rather than waiting out the cadence",
            );
        })
        .await;

        assert!(reported.len() >= 2, "two passes were reported");
    }

    /// READING DOES NOT BRING THE SNAPSHOT FORWARD; ACTING DOES.
    ///
    /// Writes the crawl makes — a directory record, a sighting, a cached thread — wait for
    /// the cadence, which is set past the test window here, so a second pass can only come
    /// from a wake. Then a settings write, which must wake it: the proof that the silence
    /// before it was the filter, not a loop that had stopped listening. The pass itself
    /// fails (no Sia session), which is fine: what is counted is that it ran.
    #[tokio::test]
    async fn reading_does_not_bring_the_snapshot_forward_and_acting_does() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let (doc, author) = (me.doc.clone(), me.author_id);
        let passes = Arc::new(Mutex::new(Vec::new()));
        let recorder = passes.clone();
        let spinning = crate::run_snapshot_loop(
            crate::SnapshotContext {
                doc: me.doc.clone(),
                blobs: me.blobs.clone(),
                author_id: me.author_id,
                sia: Arc::new(pin_sia::Session::new()),
                app_key: me.app_key,
            },
            NEVER,
            SETTLE,
            move |outcome| recorder.lock().unwrap().push(outcome.is_ok()),
        );
        let reached = |n: usize, within: Duration| {
            let passes = passes.clone();
            async move {
                let deadline = tokio::time::Instant::now() + within;
                while tokio::time::Instant::now() < deadline {
                    if passes.lock().unwrap().len() >= n {
                        return true;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                passes.lock().unwrap().len() >= n
            }
        };
        let drive = async {
            assert!(
                reached(1, Duration::from_secs(5)).await,
                "a pass runs before it ever waits"
            );
            for (collection, rkey) in [
                (pin_derive::DIRECTORY_COLLECTION, "did:dht:somebody"),
                (pin_derive::SIGHTING_COLLECTION, "channel:abc"),
                (pin_derive::THREAD_COLLECTION, "abc:def"),
            ] {
                crate::write_record(&doc, author, collection, rkey, b"x".to_vec())
                    .await
                    .expect("write");
            }
            assert!(
                !reached(2, Duration::from_millis(300)).await,
                "what the crawl reads waits for the cadence"
            );
            crate::write_record(
                &doc,
                author,
                pin_derive::FOLLOW_PERSON_COLLECTION,
                "did:dht:x",
                b"x".to_vec(),
            )
            .await
            .expect("write settings");
            assert!(
                reached(2, Duration::from_secs(5)).await,
                "an own change still wakes it, so the loop was listening all along"
            );
        };
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive => {}
        }
    }

    /// The spin guard, and the half that makes it mean anything is the END.
    ///
    /// "No second pass" is satisfied just as well by a loop that died, so this writes
    /// publish state, insists nothing happened, and THEN writes a person tally to prove the
    /// loop was listening the whole time. Without that, the test passes for the one reason it
    /// is meant to rule out.
    #[tokio::test]
    async fn publish_state_does_not_wake_it_and_the_loop_is_still_listening() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let doc = me.doc.clone();
        let author = me.author_id;

        driving(&me, |passes| async move {
            assert!(
                passes_reach(&passes, 1, Duration::from_secs(5)).await,
                "the loop publishes once before it ever waits",
            );

            // What the pass itself writes, every turn, because the publish is the
            // keep-alive. A loop woken by this is a loop woken by its own output.
            crate::write_record(
                &doc,
                author,
                pin_derive::PUBLISHED_COLLECTION,
                "directory",
                b"x".to_vec(),
            )
            .await
            .expect("write publish state");

            assert!(
                !passes_reach(&passes, 2, Duration::from_millis(300)).await,
                "publishing is not its own trigger",
            );

            // And the loop is alive and still watching, so the silence above was a filter
            // rather than a corpse.
            crate::write_record(
                &doc,
                author,
                pin_derive::PERSON_TALLY_COLLECTION,
                "self",
                b"x".to_vec(),
            )
            .await
            .expect("write person tally");

            assert!(
                passes_reach(&passes, 2, Duration::from_secs(5)).await,
                "the stream was still being read",
            );
        })
        .await;
    }

    /// What a BURST costs, measured rather than assumed — and it is not what `settle`'s
    /// name suggests.
    ///
    /// The wait consumes ONE event and then settles, so the writes that landed behind it
    /// are still queued and the next wait returns on them immediately. Four writes are
    /// four wakes, and the settle only decides how long after the first one the pass runs.
    /// It buys the pass a fuller view of the burst; it does not coalesce anything.
    ///
    /// So what bounds the cost of a burst is NOT this: it is the fingerprint inside
    /// `publish_identity_once`, which re-uploads the directory blob only when its content
    /// moved. A redundant pass still republishes the pkarr packet, because that publish IS
    /// the keep-alive and is unconditional — so N writes are N signed DHT packets. Bounded
    /// by what a person actually did, so it is not a spin, and that is the whole of why it
    /// is acceptable rather than fixed.
    ///
    /// Pinned because it was ASSERTED the other way in this loop's own doc comment before
    /// anything ran it. If a drain ever lands ahead of the settle this test is what says
    /// the behaviour changed on purpose.
    #[tokio::test]
    async fn a_burst_costs_a_pass_per_write_and_the_settle_does_not_coalesce() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let doc = me.doc.clone();
        let author = me.author_id;

        let reported = driving(&me, |passes| async move {
            assert!(
                passes_reach(&passes, 1, Duration::from_secs(5)).await,
                "the loop publishes once before it ever waits",
            );

            for i in 0..4u8 {
                crate::write_record(
                    &doc,
                    author,
                    pin_derive::PERSON_TALLY_COLLECTION,
                    "self",
                    vec![i],
                )
                .await
                .expect("write person tally");
            }

            // Five: the first pass plus one per write. Waiting well past the settle, so
            // this is where the count lands rather than where it happens to be caught.
            assert!(
                passes_reach(&passes, 5, Duration::from_secs(5)).await,
                "each queued write is its own wake",
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        })
        .await;

        assert_eq!(
            reported.len(),
            5,
            "four writes cost four passes beyond the first, and no more",
        );
    }
    /// Run the engagement loop until `drive` says it is done.
    ///
    /// Its cadence is the one a doc wake is meant to replace: before the wake existed, the
    /// only reason to run every 30 seconds was to notice a gesture of this identity's own,
    /// which the frontend writes straight into the doc. So `NEVER` here is not merely a
    /// long timer — it is the whole point, since a second pass under it can have come from
    /// nothing but the stream.
    async fn driving_engagement<F, Fut>(
        me: &Identity,
        drive: F,
    ) -> Vec<Result<crate::EngagementOutcome, String>>
    where
        F: FnOnce(Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        driving_engagement_with(me.engagement_ctx(), me, drive).await
    }

    /// `driving_engagement` over a context the test already holds, so it can knock into the
    /// same inbox the loop takes from.
    async fn driving_engagement_with<F, Fut>(
        ctx: crate::EngagementContext<FakeNetwork>,
        me: &Identity,
        drive: F,
    ) -> Vec<Result<crate::EngagementOutcome, String>>
    where
        F: FnOnce(Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let passes = Arc::new(Mutex::new(Vec::new()));
        let recorder = passes.clone();
        let spinning = crate::run_engagement_loop(
            ctx,
            me.did.clone(),
            NEVER,
            20,
            || "2026-09-26T00:00:00.000Z".to_string(),
            move |outcome| recorder.lock().unwrap().push(outcome),
        );
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive(passes.clone()) => {}
        }
        let held = passes.lock().unwrap();
        held.clone()
    }

    /// A PASS WAITING ON THE NETWORK LEAVES THE DOC ANSWERING.
    ///
    /// The loop's first pass crawls, and the one person followed takes three seconds to
    /// resolve. Writes made meanwhile each produce an event for the loop's subscription, which
    /// it takes only between passes — so before the drain, the doc stopped at about the 321st
    /// and every read and write waited on a pass that was itself waiting.
    #[tokio::test]
    async fn a_pass_waiting_on_the_network_leaves_the_doc_answering() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        me.follows_and_publishes(&[alice.did.as_str()]).await;
        world.slow_resolves(Duration::from_secs(3));
        let doc = me.doc.clone();
        let author = me.author_id;

        // A regression panics here naming the write, and the run then hangs in teardown: a
        // store whose worker has stuck does not shut down behind it.
        driving_engagement(&me, |passes| async move {
            // Into the crawl, and waiting on the resolve.
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(passes.lock().unwrap().is_empty(), "still in the first pass");
            for i in 0..1_000 {
                let rkey = format!("r{i};");
                let write = crate::write_record(&doc, author, "probe", &rkey, vec![1]);
                tokio::time::timeout(Duration::from_secs(2), write)
                    .await
                    .unwrap_or_else(|_| panic!("the doc stopped answering at write {i}"))
                    .expect("write");
            }
        })
        .await;
    }

    /// A KNOCK IS TAKEN WHILE A PASS IS STILL CRAWLING.
    ///
    /// The first pass reads a followed person whose resolve takes three seconds; a like
    /// knocked meanwhile is held and folded, and reported, before that pass ends.
    #[tokio::test]
    async fn a_knock_is_taken_while_a_pass_crawls() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let stranger = Identity::new(&world, 3).await;
        me.follows_and_publishes(&[alice.did.as_str()]).await;
        world.slow_resolves(Duration::from_secs(3));
        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&stranger.app_key),
            pin_engagement::KIND_LIKE,
            &pin_crypto::engagement_subject(
                &pin_crypto::channel_id(&me.channel_key()),
                "2026-09-12T00:00:00.000Z",
            ),
            "version-1",
            "2026-09-26T00:00:00.000Z",
            None,
        )
        .expect("sign");
        let ctx = me.engagement_ctx();
        let inbox = ctx.inbox.clone();

        let reports = driving_engagement_with(ctx, &me, |passes| async move {
            // Into the crawl, and waiting on the resolve.
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(pin_rpc::HeyHandler::new(inbox)
                .accept_knock(&pin_rpc::hey_request(&serde_json::to_value(&like).unwrap())));
            let deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
            while tokio::time::Instant::now() < deadline {
                if passes
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|r| r.as_ref().is_ok_and(|o| o.knocks_taken && o.knocked == 1))
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;

        let taken = reports
            .iter()
            .position(|r| r.as_ref().is_ok_and(|o| o.knocks_taken && o.knocked == 1));
        let passed = reports
            .iter()
            .position(|r| r.as_ref().is_ok_and(|o| !o.knocks_taken));
        assert!(taken.is_some(), "the knock was taken: {reports:?}");
        assert!(
            passed.is_none(),
            "and the crawling pass had not finished when it was"
        );
    }

    /// A KNOCK IS TAKEN WHILE THE LAST ONE'S FLOOR IS STILL UPLOADING.
    ///
    /// The floor lock is held here, standing in for an upload that takes seconds. Two likes
    /// knocked one after the other are each taken and folded with the floor still blocked,
    /// and the floor lane reports once the lock comes back.
    #[tokio::test]
    async fn a_knock_is_taken_while_a_floor_uploads() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        me.follows_and_publishes(&[]).await;
        let subject = pin_crypto::engagement_subject(
            &pin_crypto::channel_id(&me.channel_key()),
            "2026-09-12T00:00:00.000Z",
        );
        let like = |seed: u8| {
            let stranger = [seed; 32];
            pin_engagement::Endorsement::sign(
                &pin_derive::did_dht_seed(&stranger),
                pin_engagement::KIND_LIKE,
                &subject,
                "version-1",
                "2026-09-26T00:00:00.000Z",
                None,
            )
            .expect("sign")
        };
        let ctx = me.engagement_ctx();
        let inbox = ctx.inbox.clone();
        let floor_lock = ctx.floor_lock.clone();
        let knock =
            |seed: u8| {
                assert!(pin_rpc::HeyHandler::new(inbox.clone()).accept_knock(
                    &pin_rpc::hey_request(&serde_json::to_value(like(seed)).unwrap())
                ));
            };
        let taken = |passes: &Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>| {
            passes
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.as_ref().is_ok_and(|o| o.knocks_taken && o.knocked == 1))
                .count()
        };
        let floors = |passes: &Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>| {
            passes
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.as_ref().is_ok_and(|o| o.floor_lane && o.floors == 1))
                .count()
        };
        let until = |passes: Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>,
                     done: Box<dyn Fn(&Arc<Mutex<Vec<_>>>) -> bool>| async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            while tokio::time::Instant::now() < deadline {
                if done(&passes) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            false
        };

        driving_engagement_with(ctx, &me, |passes| async move {
            // Past the first pass, which publishes floors of its own.
            assert!(folds_reach(&passes, 1, Duration::from_secs(3)).await);
            let held = floor_lock.hold("test").await;
            knock(7);
            assert!(
                until(passes.clone(), Box::new(move |p| taken(p) == 1)).await,
                "the first knock is taken"
            );
            knock(8);
            assert!(
                until(passes.clone(), Box::new(move |p| taken(p) == 2)).await,
                "and the second, with the first one's floor still blocked"
            );
            assert_eq!(floors(&passes), 0, "nothing has reached the floor yet");
            drop(held);
            assert!(
                until(passes.clone(), Box::new(move |p| floors(p) >= 1)).await,
                "the floor lane reports once it can upload"
            );
        })
        .await;
    }

    /// Wait for at least `n` engagement passes, or give up after `within`.
    async fn folds_reach(
        passes: &Arc<Mutex<Vec<Result<crate::EngagementOutcome, String>>>>,
        n: usize,
        within: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        while tokio::time::Instant::now() < deadline {
            if passes.lock().unwrap().len() >= n {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        passes.lock().unwrap().len() >= n
    }

    #[tokio::test]
    async fn a_gesture_wakes_the_fold_rather_than_waiting_out_the_cadence() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = me.engagement_ctx();
        let gestures = crate::GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: ctx.asks.clone(),
        };

        let reported = driving_engagement_with(ctx, &me, |passes| async move {
            assert!(
                folds_reach(&passes, 1, Duration::from_secs(5)).await,
                "the loop folds once before it ever waits",
            );

            // Liking something is a command. The cadence is ten minutes away and no knock
            // is coming, so a second pass can only have come from its ask.
            crate::endorse(
                &gestures,
                pin_engagement::KIND_LIKE,
                &crate::Endorsed::Post {
                    channel_id: "chan".into(),
                    published_at: "2026-10-18T00:00:00.000Z".into(),
                    attachment: None,
                },
                "v1",
                None,
                "2026-10-18T00:00:01.000Z",
            )
            .await
            .expect("like");

            assert!(
                folds_reach(&passes, 2, Duration::from_secs(5)).await,
                "a gesture wakes the fold",
            );
        })
        .await;

        assert!(reported.len() >= 2, "two passes were reported");
    }

    /// A WAKE FOLDS AND DOES NOT CRAWL, which is the property the knock already has and
    /// the one a local write could quietly take away.
    ///
    /// The tick a wake does not advance is what spaces the crawl out, so a pass that both
    /// woke early and crawled would let whatever does the waking set the schedule on which
    /// this identity resolves and downloads every directory in its graph. Somebody else's
    /// knocks are the sharp version; fifty likes of your own in a row is the same shape.
    ///
    /// Observable because the identity has a graph actor AND a post: a crawling pass reaches
    /// two where a folding one reaches one, and the difference is exactly the actor whose
    /// directory was resolved.
    #[tokio::test]
    async fn a_woken_pass_folds_without_crawling() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let them = Identity::new(&world, 2).await;
        world.publish(
            &them.did,
            "sia://them-dir",
            serde_json::json!({
                "profile": { "$type": "dev.sia.pin.profile", "username": "them" },
                "channels": [],
                "handleFollows": [],
            }),
        );
        me.follows_and_publishes(&[&them.did]).await;
        let doc = me.doc.clone();
        let author = me.author_id;

        let reported = driving_engagement(&me, |passes| async move {
            assert!(
                folds_reach(&passes, 1, Duration::from_secs(5)).await,
                "the first pass crawls, so a fresh start learns what it missed",
            );

            // A block, which still wakes on a write made here.
            crate::write_record(
                &doc,
                author,
                pin_derive::BLOCK_COLLECTION,
                "did:dht:nobody",
                b"{}".to_vec(),
            )
            .await
            .expect("write block");

            assert!(
                folds_reach(&passes, 2, Duration::from_secs(5)).await,
                "the block woke a second pass",
            );
        })
        .await;

        let reached = |i: usize| reported[i].as_ref().expect("a pass ran").reached;
        // Two on a crawling pass: this identity, whose own endorsements are read locally
        // and cost no network, plus the actor whose directory was resolved and downloaded.
        // One on a folding pass — a fold always reads its own, which is why the difference
        // between the two numbers is the crawl and not the fold.
        assert_eq!(reached(0), 2, "the first pass read the graph");
        assert_eq!(reached(1), 1, "the woken pass read only its own");
    }

    /// A command asking for a pass wakes one with nothing written, and it folds without
    /// crawling, as a woken pass does. Following somebody is how: the settings command asks,
    /// and the pass reads the person newly followed.
    #[tokio::test]
    async fn being_asked_wakes_a_fold_without_crawling() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let them = Identity::new(&world, 2).await;
        world.publish(
            &them.did,
            "sia://them-dir",
            serde_json::json!({
                "profile": { "$type": "dev.sia.pin.profile", "username": "them" },
                "channels": [],
                "handleFollows": [],
            }),
        );
        me.follows_and_publishes(&[&them.did]).await;
        let ctx = me.engagement_ctx();
        let asks = ctx.asks.clone();

        let reported = driving_engagement_with(ctx, &me, |passes| async move {
            assert!(folds_reach(&passes, 1, Duration::from_secs(5)).await);
            asks.engage();
            assert!(
                folds_reach(&passes, 2, Duration::from_secs(5)).await,
                "asked, it folds rather than waiting out the cadence",
            );
        })
        .await;

        let reached = |i: usize| reported[i].as_ref().expect("a pass ran").reached;
        assert_eq!(reached(0), 2, "the first pass read the graph");
        assert_eq!(reached(1), 1, "the asked pass read only its own");
    }

    /// The spin guard, with the liveness half that makes it mean anything.
    ///
    /// "No second pass" is satisfied just as well by a loop that died, so this writes the
    /// log the pass itself writes, insists nothing happened, and THEN writes a
    /// block to prove the stream was being read the whole time.
    #[tokio::test]
    async fn its_own_log_does_not_wake_it_and_the_loop_is_still_listening() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let doc = me.doc.clone();
        let author = me.author_id;

        driving_engagement(&me, |passes| async move {
            assert!(
                folds_reach(&passes, 1, Duration::from_secs(5)).await,
                "the loop folds once before it ever waits",
            );

            // What a pass writes when it accepts a record. Gated on substance, so waking
            // on it would settle rather than spin — which is why nothing would go wrong
            // loudly and why this is worth pinning.
            crate::write_record(
                &doc,
                author,
                pin_derive::ENGAGEMENT_LOG_COLLECTION,
                "like:abc:did:dht:x",
                b"x".to_vec(),
            )
            .await
            .expect("write log");

            assert!(
                !folds_reach(&passes, 2, Duration::from_millis(300)).await,
                "the fold is not woken by its own output",
            );

            // A block, which still wakes on a write made here.
            crate::write_record(
                &doc,
                author,
                pin_derive::BLOCK_COLLECTION,
                "did:dht:nobody",
                b"{}".to_vec(),
            )
            .await
            .expect("write block");

            assert!(
                folds_reach(&passes, 2, Duration::from_secs(5)).await,
                "the stream was still being read",
            );
        })
        .await;
    }
}

/// Scenarios: who becomes visible to whom, and when.
///
/// Each of these runs the SHIPPED pass over real docs. The only substitution is the two
/// reads in `net::Network`, so what is under test is the crawl itself rather than a second
/// model of it.
#[cfg(test)]
mod visibility {
    use super::*;

    /// A directory as an identity publishes one.
    fn directory(name: &str, follows: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "profile": { "$type": "dev.sia.pin.profile", "username": name },
            "channels": [],
            "handleFollows": follows,
        })
    }

    /// The subject of the one post `follows_and_publishes` writes.
    ///
    /// Spelled the way `own_subjects` spells it, from the same channel key and the same
    /// `publishedAt` the harness puts in the manifest — a second spelling here would be a
    /// test agreeing with itself.
    fn own_post_subject(who: &Identity) -> String {
        pin_crypto::engagement_subject(
            &pin_crypto::channel_id(&who.channel_key()),
            "2026-09-12T00:00:00.000Z",
        )
    }

    /// What one discovery pass queued and what draining the queue then read.
    #[derive(Debug)]
    struct Passed {
        /// Read for the first time.
        resolved: usize,
        /// Held, re-read, pointer moved.
        refreshed: usize,
        unreachable: usize,
        /// Held identities the pass queued to be read again.
        refresh: usize,
        /// Held, re-read, pointer unmoved.
        unchanged: usize,
        /// Read for the first time without the pass having queued them: revealed by a read.
        revealed: usize,
    }

    /// Run one discovery pass, then drain the queue it filled, and return what both did.
    async fn pass(who: &Identity) -> Passed {
        let ctx = who.discover_ctx();
        let out = crate::discover_once(&ctx, &who.did).await.expect("pass");
        let queued: std::collections::BTreeSet<String> =
            ctx.asks.queue().ready().into_iter().collect();
        let drained = crate::queue::drain_ready(&ctx, &who.did, "2026-09-12T00:00:00.000Z").await;
        Passed {
            refresh: out.refresh,
            unchanged: drained.unchanged,
            resolved: drained.new.len(),
            refreshed: drained.moved,
            unreachable: drained.unreachable,
            revealed: drained.new.iter().filter(|d| !queued.contains(*d)).count(),
        }
    }

    /// A PASS RE-READS WHO IS HELD OUTSIDE THE GRAPH, and an unmoved pointer costs no
    /// download. Alice is john's own graph, so the engagement crawl keeps her and the pass
    /// leaves her alone.
    #[tokio::test]
    async fn a_pass_re_reads_who_is_held_outside_the_graph() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        let first = pass(&john).await;
        assert_eq!(first.resolved, 1, "carol is read");

        let again = pass(&john).await;
        assert_eq!(again.refresh, 1, "carol, and not alice");
        assert_eq!(again.unchanged, 1, "her pointer has not moved");
        assert_eq!(again.resolved + again.refreshed, 0);
    }

    /// WHO A CHANNEL NAMED SURVIVES A RESTART. A sighting is in the doc and the queue is not,
    /// so a pass queues the people a held sighting names whom nothing here has read — and
    /// only them.
    #[tokio::test]
    async fn a_pass_queues_who_a_held_sighting_names() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = Identity::new(&world, 3).await;
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows(&[]).await;
        john.hop_one(&carol.did).await;
        let sighting = serde_json::json!({
            "channelKey": pin_crypto::channel_key_to_base64(&[7u8; 32]),
            "name": "theirs",
            "author": carol.did,
            "people": [
                {"did": carol.did, "how": ["author"]},
                {"did": "did:dht:commenter", "how": ["commented"]},
                {"did": john.did, "how": ["mentioned"]},
            ],
        });
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::SIGHTING_COLLECTION,
            &pin_derive::sighting_channel_rkey("chan"),
            serde_json::to_vec(&sighting).unwrap(),
        )
        .await
        .unwrap();

        let ctx = john.discover_ctx();
        let out = crate::discover_once(&ctx, &john.did).await.expect("pass");
        assert_eq!(
            out.sighted, 1,
            "the commenter; carol is held and john is himself"
        );
        assert!(ctx.asks.queue().holds("did:dht:commenter"));
    }

    /// WHO COMMENTED ON WHAT YOU READ SURVIVES A RESTART: a pass queues the unread people
    /// a cached conversation names.
    #[tokio::test]
    async fn a_pass_queues_who_a_cached_conversation_names() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows(&[]).await;
        let comment = pin_engagement::Endorsement::sign_comment(
            &[5u8; 32],
            "subject",
            "bafkreiabc",
            "2026-10-25T00:00:00.000Z",
            None,
            "hi",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let conversation = pin_engagement::Conversation {
            comments: vec![comment.clone()],
            updated_at: "2026-10-25T00:00:00.000Z".into(),
            withheld: Vec::new(),
        };
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::THREAD_COLLECTION,
            &pin_derive::thread_rkey("chan", "subject"),
            serde_json::to_vec(&conversation).unwrap(),
        )
        .await
        .unwrap();

        let ctx = john.discover_ctx();
        let out = crate::discover_once(&ctx, &john.did).await.expect("pass");
        assert_eq!(out.cached, 1);
        assert!(ctx.asks.queue().holds(&comment.actor));
    }

    /// THE scenario: john follows alice, alice follows carol, and carol is a stranger.
    ///
    /// Nobody has to hand john anything. Alice's published record names carol, the frontier
    /// is derived from that edge, and one pass later john holds somebody he was never told
    /// about — which is the whole claim the crawl makes.
    #[tokio::test]
    async fn a_stranger_two_hops_out_becomes_visible() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows(&[&alice.did]).await;

        // Alice is john's own graph, so the engagement crawl owns her — discovery must
        // leave her alone, and with nothing else known the frontier is empty.
        let first = pass(&john).await;
        assert_eq!(first.resolved, 0, "discovery must not read its own graph");
        assert!(john.held(&alice.did).await.is_none());

        // Hop one, as the engagement crawl records it out of a read it was making anyway.
        john.hop_one(&alice.did).await;

        // Now alice's edge is held, so carol is on the frontier and one pass reaches her.
        let second = pass(&john).await;
        assert_eq!(second.resolved, 1, "carol is read");
        let held = john.held(&carol.did).await.expect("carol is held");
        assert_eq!(
            held.profile
                .as_ref()
                .and_then(|p| p.get("username"))
                .and_then(|u| u.as_str()),
            Some("carol"),
            "and john knows who she is",
        );
    }

    /// A READ QUEUES WHO IT REVEALS: everybody the directory names that nothing here has read,
    /// with anybody a packet came back for ahead of the rest.
    #[tokio::test]
    async fn a_read_queues_who_it_reveals_hinted_first() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let dave = Identity::new(&world, 4).await;
        let erin = Identity::new(&world, 5).await;
        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did, &dave.did, &erin.did, &john.did]),
        );
        world.publish(&erin.did, "sia://erin-dir", directory("erin", &[]));
        john.hop_one(&erin.did).await;
        world.hint(&dave.did);

        let ctx = john.discover_ctx();
        let visit =
            crate::discover::read_person(&ctx, &alice.did, "2026-09-13T00:00:00.000Z").await;
        assert!(matches!(visit, crate::Visit::Read { .. }));
        assert_eq!(
            ctx.asks.queue().ready(),
            [dave.did.clone(), carol.did.clone()],
            "dave hinted first; erin is held and john is never read",
        );
    }

    /// WHAT SOMEBODY LIKED LEADS TO WHO MADE IT: a read queues the authors of what their
    /// directory endorses, and a pass reaches them, without anybody following anybody.
    #[tokio::test]
    async fn a_read_queues_the_authors_of_what_it_endorses() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let mut blob = directory("alice", &[]);
        blob["endorsements"] = serde_json::json!([{
            "kind": "like", "actor": alice.did, "subject": "h", "version": "v",
            "createdAt": "2026-10-24T00:00:00.000Z", "sig": "s",
            "ref": {"didDht": carol.did, "channelID": "c", "publishedAt": "t"},
        }]);
        world.publish(&alice.did, "sia://alice-dir", blob);
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));

        let ctx = john.discover_ctx();
        crate::discover::read_person(&ctx, &alice.did, "2026-10-24T00:00:00.000Z").await;
        assert_eq!(ctx.asks.queue().ready(), [carol.did.clone()]);

        let drained = crate::queue::drain_ready(&ctx, &john.did, "2026-10-24T00:00:00.000Z").await;
        assert_eq!(drained.new, [carol.did.clone()]);
        assert!(john.held(&carol.did).await.is_some());
    }

    /// A profile visit answers the page with their directory and queues the rest of their
    /// server.
    #[tokio::test]
    async fn a_profile_visit_queues_the_rest_of_their_server() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = Identity::new(&world, 3).await;
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        let ctx = john.discover_ctx();
        let visit =
            crate::visit_person(&ctx, &john.did, &carol.did, "2026-10-25T00:00:00.000Z").await;
        assert!(matches!(visit, crate::Visit::Read { .. }));
        assert_eq!(ctx.asks.queue().ready(), [carol.did.clone()]);
    }

    /// AN UNCHANGED POINTER IS A READ WITH NO DOWNLOAD. Sia is content-addressed, so the
    /// held record stands; the blob it names is dropped here to prove nothing fetched it.
    #[tokio::test]
    async fn a_read_stops_at_an_unchanged_pointer() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = Identity::new(&world, 3).await;
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.hop_one(&carol.did).await;
        world.drop_blob("sia://carol-dir");

        let (visit, freshness) = crate::discover::read_person_reporting(
            &john.discover_ctx(),
            &carol.did,
            "2026-09-13T00:00:00.000Z",
        )
        .await;
        assert!(matches!(visit, crate::Visit::Read { .. }), "{visit:?}");
        assert_eq!(freshness, crate::discover::Freshness::Unchanged);

        // A pointer that moved is downloaded, and its blob is what the record now says.
        world.publish(&carol.did, "sia://carol-dir-2", directory("carol2", &[]));
        let (_, freshness) = crate::discover::read_person_reporting(
            &john.discover_ctx(),
            &carol.did,
            "2026-09-13T00:00:00.000Z",
        )
        .await;
        assert_eq!(freshness, crate::discover::Freshness::Moved);
        let held = john.held(&carol.did).await.expect("held");
        assert_eq!(held.url, "sia://carol-dir-2");
    }

    /// A record from an older parse is downloaded again whatever its pointer says.
    #[tokio::test]
    async fn a_read_downloads_a_record_from_an_older_parse() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = Identity::new(&world, 3).await;
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.hop_one(&carol.did).await;
        let mut old = john.held(&carol.did).await.expect("held");
        old.epoch = 0;
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            &carol.did,
            serde_json::to_vec(&old).unwrap(),
        )
        .await
        .unwrap();
        world.drop_blob("sia://carol-dir");

        let (visit, _) = crate::discover::read_person_reporting(
            &john.discover_ctx(),
            &carol.did,
            "2026-09-13T00:00:00.000Z",
        )
        .await;
        assert!(
            matches!(visit, crate::Visit::Unreachable { .. }),
            "went for the blob: {visit:?}"
        );
    }

    /// Run one ENGAGEMENT pass, crawling, and return what it did.
    ///
    /// The pass that reads the graph — and, as a byproduct, records who it read.
    async fn engagement(who: &Identity) -> crate::EngagementOutcome {
        crate::engagement_once(
            &who.engagement_ctx(),
            &who.did,
            "2026-09-12T00:00:00.000Z".to_string(),
            true,
            false,
        )
        .await
        .expect("engagement pass")
    }

    /// FOLLOWING SOMEBODY REACHES PAST THEM AT ONCE. The engagement pass a follow asks for
    /// reads the followed person and queues whoever their directory names — who they follow
    /// and whose post they liked — with no discovery pass in between.
    #[tokio::test]
    async fn the_engagement_crawl_queues_who_a_graph_actor_names() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let dave = Identity::new(&world, 4).await;
        let mut blob = directory("alice", &[&carol.did, &john.did]);
        blob["endorsements"] = serde_json::json!([{
            "kind": "like", "actor": alice.did, "subject": "h", "version": "v",
            "createdAt": "2026-10-25T00:00:00.000Z", "sig": "s",
            "ref": {"didDht": dave.did, "channelID": "c", "publishedAt": "t"},
        }]);
        world.publish(&alice.did, "sia://alice-dir", blob);
        john.follows_and_publishes(&[&alice.did]).await;

        let ctx = john.engagement_ctx();
        crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-25T00:00:00.000Z".into(),
            true,
            false,
        )
        .await
        .expect("engagement pass");
        let mut queued = ctx.asks.queue().ready();
        queued.sort();
        let mut expected = vec![carol.did.clone(), dave.did.clone()];
        expected.sort();
        assert_eq!(queued, expected, "never john, never alice");
    }

    /// HOP ONE IS FREE, which until now was asserted and never run.
    ///
    /// The engagement crawl already resolves each graph actor's packet and downloads their
    /// directory to read their endorsements. Recording who they are out of those same bytes
    /// is a parse, not a fetch — that is the claim the whole discovery arc is costed on, and
    /// the scenarios below it had to call `hop_one` by hand to get started.
    ///
    /// Sia is not connected here, so the pass CANNOT publish. That is the point: hop one has
    /// to land on the reading half, where a fake network can speak for the real one.
    #[tokio::test]
    async fn the_engagement_crawl_records_who_it_read() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;

        world.publish(&alice.did, "sia://alice-dir", directory("alice", &[]));
        john.follows_and_publishes(&[&alice.did]).await;

        let out = engagement(&john).await;

        // Two: john himself, whose endorsements are read locally and cost no network, and
        // alice, who cost one resolve and one download.
        assert_eq!(out.reached, 2, "alice's directory was read");
        let held = john.held(&alice.did).await.expect("and recorded");
        assert_eq!(
            held.profile
                .as_ref()
                .and_then(|p| p.get("username"))
                .and_then(|u| u.as_str()),
            Some("alice"),
            "out of the bytes the fold downloaded anyway",
        );
        // And not himself. Reading john would spend a resolve and a download to be told,
        // staler, what local state already holds — the same exclusion discovery makes, and
        // the reason this pass skips its own did before the crawl rather than after.
        assert!(
            john.held(&john.did).await.is_none(),
            "the crawl never reads you",
        );
    }

    /// THE WHOLE CHAIN, with nothing handed over: john follows alice, alice follows carol,
    /// and john ends up holding carol.
    ///
    /// Every scenario above starts from a manual `hop_one`, so each proves its own link and
    /// none proves they join. This one calls only the two shipped passes in the order the
    /// Curator runs them, which is the claim a live run is actually trying to check: nobody
    /// tells john about carol, and one round later he knows her.
    #[tokio::test]
    async fn john_reaches_carol_through_alice_with_nobody_telling_him() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows_and_publishes(&[&alice.did]).await;

        // Before anything runs, john knows nobody — not even the person he follows.
        assert!(john.held(&alice.did).await.is_none());

        // The engagement pass reads alice, because she is in his graph, and records her.
        engagement(&john).await;
        assert!(
            john.held(&alice.did).await.is_some(),
            "hop one, from the fold's own read",
        );

        // Her record carries the edge to carol, so carol is on the frontier — and the
        // discovery pass, whose whole job is everybody BEYOND the graph, goes and reads her.
        let out = pass(&john).await;

        assert_eq!(out.resolved, 1, "carol is read");
        let held = john.held(&carol.did).await.expect("carol is held");
        assert_eq!(
            held.profile
                .as_ref()
                .and_then(|p| p.get("username"))
                .and_then(|u| u.as_str()),
            Some("carol"),
            "and john knows who she is, having been told by nobody",
        );
    }

    /// FOLLOWING A CHANNEL CRAWLS ITS AUTHOR, which is the whole of what makes a channel
    /// a way into the network rather than a dead end.
    ///
    /// A `FollowEdge` names a channel and carries the author's did, and `graph_actors`
    /// reads that did — so following one of somebody's voices puts the PERSON in your
    /// graph, their whole directory gets read, and every edge in it lands on your frontier.
    /// Not obvious from the gesture: you followed a channel and what you get is its author.
    ///
    /// No priority is involved, and none is needed: a crawling pass reads every actor in
    /// the graph, uncapped and unordered, so a channel's author is read as promptly as
    /// anybody. What competes for a budget is DISCOVERY, and your own graph is excluded
    /// from it by construction.
    #[tokio::test]
    async fn following_a_channel_crawls_its_author() {
        let world = World::new();
        let a = Identity::new(&world, 1).await;
        let b = Identity::new(&world, 2).await;
        let c = Identity::new(&world, 3).await;

        world.publish(&b.did, "sia://b-dir", directory("b", &[&c.did]));
        world.publish(&c.did, "sia://c-dir", directory("c", &[]));

        // One channel of b's — never b themselves.
        a.follows_channel_and_publishes(&b.did, "bchannel00000001")
            .await;

        let folded = engagement(&a).await;
        assert_eq!(folded.reached, 2, "itself and the channel's author");
        assert!(
            a.held(&b.did).await.is_some(),
            "the person behind the channel is what gets a directory record",
        );

        // And because it is the whole directory that was read, the edges in it are on the
        // frontier — so following a channel reaches past its author the same way following
        // a person does.
        let out = pass(&a).await;
        assert_eq!(out.resolved, 1);
        assert!(a.held(&c.did).await.is_some());
    }

    /// A FOLLOWED PERSON NOBODY HAS READ YET DROPS NOTHING FROM THE CACHE.
    ///
    /// Following a person reads their profile feed out of the crawl's record of them, so
    /// until that record exists their channels are missing from the set the pull loop keeps
    /// — for want of a reading, not because they are gone. The loop's cleanup deletes every
    /// cached channel outside that set, and running it then would be deleting by absence.
    /// Once a full record is held the set is complete again, and the same pass drops what
    /// nothing reads.
    ///
    /// Every channel in play here is either unread or in nobody's set, so a pass makes no
    /// network call at all: what is observed is the cleanup's decision alone.
    #[tokio::test]
    async fn an_unread_follow_holds_the_pull_cleanup_until_it_is_read() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        me.follows(&[&alice.did]).await;

        crate::write_record(
            &me.doc,
            me.author_id,
            crate::SUB_COLLECTION,
            "a1",
            b"cached".to_vec(),
        )
        .await
        .expect("seed a cached channel");
        let ctx = crate::PullContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: me.app_key,
            asks: Default::default(),
            readers: None,
        };
        let cached = || async {
            crate::read_record(
                &me.doc,
                &me.blobs,
                me.author_id,
                crate::SUB_COLLECTION,
                "a1",
            )
            .await
            .expect("read")
            .is_some()
        };

        let out = crate::pull_once(&ctx, "2026-11-11T00:00:00.000Z")
            .await
            .expect("pass");
        assert_eq!(out.dropped, 0);
        assert!(cached().await, "kept while alice is unread");

        me.hold_at(
            &alice.did,
            directory("alice", &[]),
            "2026-09-12T00:00:00.000Z",
        )
        .await;
        let out = crate::pull_once(&ctx, "2026-11-11T00:00:00.000Z")
            .await
            .expect("pass");
        assert_eq!(out.dropped, 1);
        assert!(
            !cached().await,
            "dropped once the set is complete and nothing reads it"
        );
    }

    /// A MANIFEST THE PULL LOOP CACHES QUEUES WHO IT NAMES: its author, whom it reposts,
    /// whom its posts mention — never this identity, and nobody already held. (The call
    /// after the cache write needs a connected Sia session, so only this half is reached.)
    #[tokio::test]
    async fn a_cached_manifest_queues_who_it_names() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let held = Identity::new(&world, 2).await;
        world.publish(&held.did, "sia://held-dir", directory("held", &[]));
        me.hop_one(&held.did).await;
        let ctx = crate::PullContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: me.app_key,
            asks: Default::default(),
            readers: None,
        };
        let manifest = serde_json::json!({
            "version": 1, "name": "theirs", "description": "", "authorPubkey": "",
            "publishedAt": "2026-10-01T00:00:00.000Z",
            "items": [{
                "id": "obj-1", "itemURL": "sia://post-1", "type": "text", "title": "",
                "summary": "@x", "publishedAt": "2026-10-01T00:00:01.000Z",
                "mimeType": "text/plain", "byteSize": 2,
                "facets": [{"index": {"byteStart": 0, "byteEnd": 2}, "features": [
                    {"$type": "pin.mention", "did": "did:dht:mentioned"},
                    {"$type": "pin.mention", "did": me.did},
                ]}],
            }],
            "reposts": [{"didDht": held.did, "channelID": "c", "publishedAt": "t", "repostedAt": "t"}],
        })
        .to_string();
        crate::queue_named_in_manifest(&ctx, &manifest, "did:dht:author").await;
        let mut queued = ctx.asks.queue().ready();
        queued.sort();
        assert_eq!(queued, ["did:dht:author", "did:dht:mentioned"]);
    }

    /// BEING FOLLOWED TELLS YOU NOTHING. The graph is directed, and reading it is
    /// something you do from your own end of the arrow.
    ///
    /// `graph_actors` is built entirely out of YOUR settings — who you follow, who you
    /// watch. Nothing anywhere tells you who follows you, and that is not an omission: a
    /// follow lives in the FOLLOWER's directory and nothing writes into the followed
    /// identity's scope, so being followed is knowable only by having read the follower.
    /// It is why a follower count can only ever be a reverse scan of what the crawl
    /// already holds.
    ///
    /// So an identity every arrow points AT holds nothing and reaches nobody, however long
    /// it waits — it has no first record, and the discovery frontier is derived from held
    /// records. This is the shape a chain gets set up in by hand when the middle of it does
    /// the following: b follows a, b follows c, and a is left looking at an empty network.
    #[tokio::test]
    async fn being_followed_is_not_following() {
        let world = World::new();
        let a = Identity::new(&world, 1).await;
        let b = Identity::new(&world, 2).await;
        let c = Identity::new(&world, 3).await;

        // Everybody publishes. Nothing here is unreachable or unpublished — the only
        // thing wrong is which way the arrows run.
        world.publish(&a.did, "sia://a-dir", directory("a", &[]));
        world.publish(&b.did, "sia://b-dir", directory("b", &[&a.did, &c.did]));
        world.publish(&c.did, "sia://c-dir", directory("c", &[]));

        // a published a post, so its engagement pass does run its crawl half — and
        // follows nobody, so there is nobody in it.
        a.follows_and_publishes(&[]).await;
        b.follows_and_publishes(&[&a.did, &c.did]).await;

        let folded = engagement(&a).await;
        assert_eq!(
            folded.reached, 1,
            "itself and nobody else: being followed by b puts b in nobody's graph",
        );
        assert!(a.held(&b.did).await.is_none(), "not even the follower");

        let out = pass(&a).await;
        assert_eq!(out.resolved, 0, "and so the frontier is empty");
        assert!(a.held(&c.did).await.is_none(), "c is unreachable from a");

        // The same network from b's end, which is the end the arrows leave from: one pass
        // and b holds both. Nothing about the network changed — only who is asking.
        engagement(&b).await;
        assert!(b.held(&a.did).await.is_some());
        assert!(b.held(&c.did).await.is_some());
    }

    /// WHAT A PASS SCANS DOES NOT GROW WITH AN AUTHOR'S BACK CATALOGUE.
    ///
    /// `list_rkeys` is `Query::all()` over the whole doc with the prefix stripped in Rust,
    /// so it costs the size of the doc however small the collection. Both per-subject
    /// gathers used to open with one — so a pass paid two WHOLE-DOC SCANS PER TOUCHED
    /// SUBJECT, and `touched` is seeded from every subject in `found`, which includes this
    /// identity's own endorsements. An author's own auto-pin keeps every post they have ever
    /// published in `touched` forever, so the multiplier was the size of the back catalogue
    /// rather than the number of things that moved.
    ///
    /// Asserted as an EQUALITY between two catalogue sizes rather than against a fixed
    /// number, so it locks the property — scans are a function of the pass, not of the
    /// subjects — and survives the pass gaining or losing a scan for unrelated reasons.
    ///
    /// The non-zero check is not decoration. This counter is thread-local and only sees work
    /// that stayed on the test's own thread, and the scenario only folds anything because
    /// `endorses_own_posts` put the subjects in `found` — either could silently make this
    /// a comparison of two zeroes, which is the shape of a cost test that measures nothing.
    #[tokio::test]
    async fn scanning_does_not_scale_with_the_subjects_a_pass_folds() {
        async fn scans_for(posts: usize, seed: u8) -> usize {
            let world = World::new();
            let who = Identity::new(&world, seed).await;
            who.publishes_posts(posts).await;
            who.has_run_before().await;
            who.endorses_own_posts(posts).await;

            let ctx = who.engagement_ctx();
            crate::scans::reset();
            let folded = crate::engagement_once(
                &ctx,
                &who.did,
                "2026-09-12T00:00:00.000Z".to_string(),
                false,
                false,
            )
            .await
            .expect("engagement pass");
            let scanned = crate::scans::taken();

            // `tallies` counts tallies PUBLISHED, and this context's Sia session is
            // deliberately disconnected — so the gate is that every subject was folded and
            // tried, which is the work the scans are being counted for.
            // `tallies` is the per-SUBJECT counter — a tally written into the channel doc,
            // which needs no Sia. (`published`/`publish_failed` are per CHANNEL and would
            // read 1 however many posts there are, which is the wrong gate and was the
            // first one tried.)
            assert_eq!(
                folded.tallies, posts,
                "one tally per post, so every subject was folded and the scans counted                  below are the scans of doing that work",
            );
            assert_eq!(folded.cleared, 0, "and none of them folded to nothing");
            scanned
        }

        let one = scans_for(1, 1).await;
        let five = scans_for(5, 2).await;

        assert!(one > 0, "the counter saw this pass at all");
        assert_eq!(
            one, five,
            "five posts cost the same scans as one — the gathers take the list rather than \
             each taking their own",
        );
    }

    /// A FOLD-ONLY PASS FOLDS WHAT MOVED, AND A CRAWLING PASS FOLDS EVERYTHING HELD.
    ///
    /// `touched` used to be seeded from every subject in `found`, and `found` always holds
    /// this identity's own endorsements — so an author's own auto-pin kept every post they
    /// had ever published in `touched`, and a pass every 30 seconds read every record behind
    /// every one of them to conclude nothing had changed. Now a subject is marked where it
    /// moves, which is what the comment lane already did.
    ///
    /// The crawling half is the self-healing the old seeding gave for free, and the last
    /// step is what it is for: a tally lost from the channel doc is invisible to a pass
    /// that only folds what moved, because nothing moved. A crawling pass puts it back.
    /// A floor publish that fails says what failed, not only that something did. This
    /// harness's Sia session is disconnected, so the tallies floor fails for real.
    #[tokio::test]
    async fn a_failed_floor_publish_says_what_failed() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.publishes_posts(1).await;
        john.endorses_own_posts(1).await;

        let pass = crate::engagement_once(
            &john.engagement_ctx(),
            &john.did,
            "2026-09-12T00:00:00.000Z".to_string(),
            false,
            false,
        )
        .await
        .expect("engagement pass");

        assert_eq!(pass.publish_failed, 1);
        let channel_id = pin_crypto::channel_id(&john.channel_key());
        assert!(
            pass.problems
                .iter()
                .any(|p| p.starts_with(&format!("{channel_id}: tallies floor: "))),
            "{:?}",
            pass.problems
        );
    }

    #[tokio::test]
    async fn a_fold_only_pass_folds_what_moved_and_a_crawl_folds_everything() {
        async fn fold(who: &Identity, crawl: bool) -> crate::EngagementOutcome {
            crate::engagement_once(
                &who.engagement_ctx(),
                &who.did,
                "2026-09-12T00:00:00.000Z".to_string(),
                crawl,
                false,
            )
            .await
            .expect("engagement pass")
        }

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.publishes_posts(5).await;
        john.has_run_before().await;
        john.endorses_own_posts(5).await;

        let first = fold(&john, false).await;
        assert_eq!(
            first.folded, 5,
            "every post's record is written, so every post moved"
        );
        assert_eq!(first.tallies, 5);

        assert_eq!(
            fold(&john, false).await.folded,
            0,
            "and on the next fold-only pass nothing moved, so nothing is folded — the back              catalogue is no longer re-read every 30 seconds",
        );

        // One new gesture on one post is one subject's worth of work.
        let subject = own_post_subject(&john);
        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&john.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-09-12T00:00:02.000Z",
            None,
        )
        .expect("sign");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_LIKE, &subject),
            serde_json::to_vec(&like).expect("encode"),
        )
        .await
        .expect("write endorsement");
        let liked = fold(&john, false).await;
        assert_eq!(
            liked.folded, 1,
            "the one post that moved, and only that one"
        );
        assert_eq!(liked.tallies, 1, "and its count reaches the channel");

        // Lose one post's published tally, which is what a pass failing between writing a
        // record and folding its subject leaves behind.
        let ctx = john.engagement_ctx();
        let channel_id = pin_crypto::channel_id(&john.channel_key());
        let channel_doc = crate::engagement::open_channel_doc(&ctx, &channel_id)
            .await
            .expect("channel doc");
        channel_doc
            .del(john.author_id, crate::engagement::tally_key(&subject))
            .await
            .expect("drop the tally");

        let blind = fold(&john, false).await;
        assert_eq!(
            (blind.folded, blind.tallies),
            (0, 0),
            "a fold-only pass cannot see it: nothing moved",
        );

        let crawled = fold(&john, true).await;
        assert_eq!(
            crawled.folded, 5,
            "a crawling pass folds every post the log holds"
        );
        assert_eq!(
            crawled.tallies, 1,
            "and republishes only the one that was lost — the gate still holds for the rest",
        );
    }

    /// A GRAPH ACTOR'S WITHDRAWAL KNOCK IS APPLIED ON A FOLD-ONLY PASS.
    ///
    /// Alice is in john's graph and john holds her like from an earlier crawl. She takes it
    /// back, and her Curator knocks the signed withdrawal. The verdict treats a record in
    /// `found` as "read from the actor's own directory this pass" and ignores a withdrawal
    /// that the same pass read contradicted — right on a crawl, where `found` is what was
    /// read. A fold-only pass reads nobody, so nothing it holds contradicts her, and her
    /// withdrawal should land now rather than waiting for the next crawl.
    #[tokio::test]
    async fn a_graph_actors_withdrawal_lands_on_a_fold_only_pass() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[&alice.did]).await;

        let subject = own_post_subject(&john);
        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
        )
        .expect("sign like");
        // Held, as an earlier crawl of her directory would have left it.
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            &pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_LIKE, &alice.did),
            serde_json::to_vec(&like).expect("encode"),
        )
        .await
        .expect("hold like");

        let withdrawal = pin_engagement::Retraction::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "2026-09-12T00:00:02.000Z",
        )
        .expect("sign withdrawal");
        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        assert!(handler.accept_knock(&pin_rpc::hey_request(
            &serde_json::to_value(&withdrawal).expect("encode")
        )));

        let folded = crate::testnet::woken(&ctx, &john.did, "2026-09-12T00:00:03.000Z".to_string())
            .await
            .expect("engagement pass");

        assert_eq!(
            (folded.retractions_applied, folded.retractions_ignored),
            (1, 0),
            "her withdrawal is applied, not ignored until the next crawl",
        );
    }

    /// WHAT A FOLD-ONLY PASS READS DOES NOT GROW WITH WHAT THE GRAPH HAS ENDORSED.
    ///
    /// A fold reads its counts straight from the log, so the records held for graph actors
    /// have no job on a pass that reads nobody. Asserted as an equality between one held
    /// record and five, with the same non-zero gate as the scan test.
    #[tokio::test]
    async fn a_fold_only_pass_does_not_read_what_the_graph_endorsed() {
        async fn reads_for(actors: usize, seed: u8) -> usize {
            let world = World::new();
            let john = Identity::new(&world, seed).await;
            let dids: Vec<String> = (0..actors).map(|i| format!("did:dht:{i:0>52}")).collect();
            let refs: Vec<&str> = dids.iter().map(String::as_str).collect();
            john.follows_and_publishes(&refs).await;
            john.has_run_before().await;
            let subject = own_post_subject(&john);
            for did in &dids {
                // Only read, never verified here, so a plain record is enough to count.
                let record = serde_json::json!({
                    "kind": "like",
                    "actor": did,
                    "subject": subject,
                    "version": "version-1",
                    "createdAt": "2026-09-12T00:00:01.000Z",
                    "sig": pin_crypto::b64_encode(&[7u8; 64]),
                });
                crate::write_record(
                    &john.doc,
                    john.author_id,
                    pin_derive::ENGAGEMENT_LOG_COLLECTION,
                    &pin_derive::engagement_log_rkey(&subject, "like", did),
                    serde_json::to_vec(&record).expect("encode"),
                )
                .await
                .expect("hold");
            }

            let ctx = john.engagement_ctx();
            crate::reads::reset();
            crate::engagement_once(
                &ctx,
                &john.did,
                "2026-09-12T00:00:02.000Z".to_string(),
                false,
                false,
            )
            .await
            .expect("engagement pass");
            crate::reads::taken()
        }

        let one = reads_for(1, 1).await;
        let five = reads_for(5, 2).await;
        assert!(one > 0, "the counter saw this pass at all");
        assert_eq!(
            one, five,
            "five actors' held records cost a fold-only pass the same reads as one",
        );
    }

    /// A FULL INBOX IS REPORTED, where it used to be silent on both sides.
    ///
    /// A refusal loses nothing: the sender writes no delivery mark and re-knocks on its own
    /// cadence forever, with no attempt cap anywhere. What it costs is one retry period of
    /// delay per refusal — and, until this counted, an instance whose drain could not keep
    /// up with arrivals read exactly like one nobody was knocking. The sender sees a failed
    /// stream, which is also what an offline node looks like; this side recorded nothing.
    ///
    /// Asserted from an identity that has published nothing, which is still one that can be
    /// followed — so it drains, and reports that it turned people away rather than a bare
    /// `not_ours` that says the knocks were somebody else's problem.
    #[tokio::test]
    async fn a_refused_knock_is_counted_rather_than_silent() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        // A settings record and nothing else. Without one the pass errors above the drain and
        // never reaches the count.
        john.follows(&[]).await;
        let ctx = john.engagement_ctx();

        // Through the real handler, so what fills the inbox is what a knock does.
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let frame = pin_rpc::hey_request(&serde_json::json!({ "kind": "like" }));
        for _ in 0..pin_rpc::MAX_INBOX {
            assert!(handler.accept_knock(&frame), "the inbox takes these");
        }
        assert!(
            !handler.accept_knock(&frame),
            "and turns this one away, which is the thing being counted",
        );

        let folded = crate::take_knocks(&ctx, &john.did, "2026-09-12T00:00:00.000Z".to_string())
            .await
            .expect("engagement pass");

        assert_eq!(folded.knocks_refused, 1, "the refusal reaches the outcome");
    }

    /// A PASS CHECKS THE FLOOR ONLY WHERE IT FOLDED, AND A CRAWL CHECKS EVERY CHANNEL.
    ///
    /// A fold is the only writer of a channel's tallies and conversations, so a channel with
    /// nothing folded has nothing new to put on Sia. The crawl checks them all, which is what
    /// retries an upload that failed.
    #[tokio::test]
    async fn a_pass_checks_the_floor_only_where_it_folded() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        alice.publishing_n(serde_json::json!({}), 1).await;
        let ctx = alice.engagement_ctx();
        let pass = |crawl: bool| {
            let (ctx, did) = (&ctx, alice.did.clone());
            async move {
                crate::engagement_once(ctx, &did, "2026-10-18T00:00:00.000Z".into(), crawl, false)
                    .await
                    .expect("engagement pass")
            }
        };
        // The first pass folds everything, a block mark never having been written.
        pass(false).await;
        assert_eq!(pass(false).await.floors, 0, "nothing folded, no floor read");
        assert_eq!(
            pass(true).await.floors,
            1,
            "the crawl checks the one channel"
        );
    }

    /// A pass publishes the member tree of an owned channel somebody is seated in, and of no
    /// other. Through the real pass: the roster is written as `invite` writes it, and the
    /// session is disconnected, so an attempt is visible as a failure and its absence as
    /// nothing at all.
    #[tokio::test]
    async fn a_pass_publishes_the_member_tree_of_a_seated_channel_only() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        // Members-only, the one kind with a member tree: seating somebody moves who may be
        // counted, which folds the channel and so checks its floor.
        alice.publishing_private(serde_json::json!({})).await;
        let ctx = alice.engagement_ctx();
        let pass = || async {
            crate::engagement_once(
                &ctx,
                &alice.did,
                "2026-10-01T00:00:00.000Z".into(),
                false,
                false,
            )
            .await
            .expect("engagement pass")
        };

        let unseated = pass().await;
        assert_eq!(unseated.members_failed, 0, "no roster, no attempt");

        crate::members::invite(
            &alice.doc,
            &alice.blobs,
            alice.author_id,
            &alice.app_key,
            &alice.channel_key(),
            "did:dht:member",
            &pin_crypto::enc_public(&[9u8; 32]),
            "2026-10-01T00:00:00.000Z",
            &Default::default(),
        )
        .await
        .expect("invite");
        let seated = pass().await;
        assert_eq!(seated.members_failed, 1, "one channel, one attempt");
        assert_eq!(seated.members_published, 0);
    }

    /// A FOLLOW OF A CHANNEL IS COUNTED ON THE CHANNEL, one to one.
    ///
    /// A follow names the channel rather than any post in it, and a public channel is a
    /// subject of its own, so the follow folds into that channel's tally exactly as a like
    /// folds into a post's. The author's own follow of their channel counts, which is what
    /// puts them among its followers from the moment it exists; a stranger's arrives by
    /// knock, since nothing about being followed puts the follower in the author's graph.
    #[tokio::test]
    async fn a_knocked_channel_follow_is_counted_beside_the_authors_own() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        let channel_id = pin_crypto::channel_id(&alice.channel_key());
        alice.publishing_n(serde_json::json!({}), 1).await;

        let own = pin_engagement::Endorsement::sign_channel_follow(
            &pin_derive::did_dht_seed(&alice.app_key),
            &alice.did,
            &channel_id,
            "2026-09-12T00:00:00.000Z",
        )
        .expect("sign");
        crate::write_record(
            &alice.doc,
            alice.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_FOLLOW, &channel_id),
            serde_json::to_vec(&own).expect("encode"),
        )
        .await
        .expect("write the author's own follow");

        let ctx = alice.engagement_ctx();
        // Her own follow is taken in by a pass, as the write to `endorse` wakes one.
        crate::testnet::woken(&ctx, &alice.did, "2026-09-12T00:00:00.500Z".to_string())
            .await
            .expect("engagement pass");
        let bobs = pin_engagement::Endorsement::sign_channel_follow(
            &pin_derive::did_dht_seed(&bob.app_key),
            &alice.did,
            &channel_id,
            "2026-09-12T00:00:01.000Z",
        )
        .expect("sign");
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        assert!(handler.accept_knock(&pin_rpc::hey_request(
            &serde_json::to_value(&bobs).expect("encode")
        )));

        let folded =
            crate::testnet::woken(&ctx, &alice.did, "2026-09-12T00:00:02.000Z".to_string())
                .await
                .expect("engagement pass");
        assert_eq!(folded.knocked, 1, "bob's follow is hers to count");

        let channel_doc = crate::engagement::open_channel_doc(&ctx, &channel_id)
            .await
            .expect("channel doc");
        let k = alice.channel_key();
        let sealing = crate::doc_sealing(pin_channel::author_sealing(&alice.app_key, &k));
        let tally = crate::engagement::read_tally(&ctx, &channel_doc, &sealing, &channel_id)
            .await
            .expect("the channel has a tally of its own");
        assert_eq!(tally.kinds[pin_engagement::KIND_FOLLOW].count, 2);
        assert!(
            tally.kinds[pin_engagement::KIND_FOLLOW].records.is_none(),
            "a public channel's followers are found by reading them, not published as a list"
        );

        // And what sits in the doc is sealed under the content key. The doc stays put
        // across a rotation, so a value readable as it stands — or with K, which every
        // removed member keeps — would be readable by everyone the rotation removed.
        let entry = channel_doc
            .get_one(
                iroh_docs::store::Query::single_latest_per_key()
                    .key_exact(crate::engagement::tally_key(&channel_id)),
            )
            .await
            .unwrap()
            .unwrap();
        let raw = alice.blobs.get_bytes(entry.content_hash()).await.unwrap();
        assert!(serde_json::from_slice::<serde_json::Value>(&raw).is_err());
        let blob = std::str::from_utf8(&raw).unwrap();
        let author = crate::own_did(&alice.app_key);
        let signer = pin_channel::Signer::Author(&author);
        assert!(
            pin_channel::open(&k, blob, pin_channel::Kind::DocValue, signer).is_err(),
            "no read key in the head"
        );
        let with_k = pin_channel::ContentKey {
            epoch: sealing.content.epoch,
            key: k,
        };
        assert!(
            pin_channel::open_with(&k, blob, &with_k, pin_channel::Kind::DocValue, signer).is_err()
        );
        assert!(pin_channel::open_with(
            &k,
            blob,
            &sealing.content,
            pin_channel::Kind::DocValue,
            signer
        )
        .is_ok());
    }

    /// Seat `member` in `author`'s channel, as the author's Members panel does.
    async fn seat(author: &Identity, member: &Identity) {
        crate::members::invite(
            &author.doc,
            &author.blobs,
            author.author_id,
            &author.app_key,
            &author.channel_key(),
            &member.did,
            &pin_crypto::enc_public(&pin_derive::enc_key_seed(&member.app_key)),
            "2026-10-05T00:00:00.000Z",
            &Default::default(),
        )
        .await
        .expect("invite");
    }

    /// A follow of `author`'s channel, signed by `who`.
    fn follow_of(author: &Identity, who: &Identity, at: &str) -> pin_engagement::Endorsement {
        pin_engagement::Endorsement::sign_channel_follow(
            &pin_derive::did_dht_seed(&who.app_key),
            &author.did,
            &pin_crypto::channel_id(&author.channel_key()),
            at,
        )
        .expect("sign")
    }

    /// The count of one kind `author`'s channel publishes for a subject, if any.
    async fn channel_count(author: &Identity, subject: &str, kind: &str) -> Option<usize> {
        channel_tally(author, subject)
            .await?
            .kinds
            .get(kind)
            .map(|k| k.count)
    }

    /// The tally `author`'s channel publishes for a subject, if any.
    async fn channel_tally(author: &Identity, subject: &str) -> Option<crate::Aggregate> {
        let ctx = author.engagement_ctx();
        let k = author.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        let channel_doc = crate::engagement::open_channel_doc(&ctx, &channel_id)
            .await
            .expect("channel doc");
        let settings = crate::read_settings(
            &author.doc,
            &author.blobs,
            author.author_id,
            &author.app_key,
        )
        .await
        .expect("settings");
        let sealing = crate::channel_sealing(
            &author.doc,
            &author.blobs,
            author.author_id,
            &author.app_key,
            &settings,
            &k,
        )
        .await
        .expect("sealing");
        crate::engagement::read_tally(&ctx, &channel_doc, &crate::doc_sealing(sealing), subject)
            .await
    }

    /// The follow count `author`'s channel publishes for itself, if any.
    async fn channel_follows(author: &Identity) -> Option<usize> {
        let channel_id = pin_crypto::channel_id(&author.channel_key());
        channel_count(author, &channel_id, pin_engagement::KIND_FOLLOW).await
    }

    /// A PRIVATE CHANNEL COUNTS ITS MEMBERS' FOLLOWS AND NOBODY ELSE'S.
    ///
    /// On a private channel following is membership, so a follow from somebody not seated
    /// is not from its audience — a stranger who knocked one, or a member since removed,
    /// whose Curator still holds the old key. Removing a member takes their follow out of
    /// the count on the next pass that folds the channel.
    #[tokio::test]
    async fn a_private_channel_counts_its_members_follows_and_nobody_elses() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        alice.publishing_private(serde_json::json!({})).await;
        seat(&alice, &bob).await;

        let ctx = alice.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        for who in [&bob, &carol] {
            let record = follow_of(&alice, who, "2026-10-05T00:00:01.000Z");
            assert!(handler.accept_knock(&pin_rpc::hey_request(
                &serde_json::to_value(&record).expect("encode")
            )));
        }
        let folded =
            crate::testnet::woken(&ctx, &alice.did, "2026-10-05T00:00:02.000Z".to_string())
                .await
                .expect("engagement pass");
        assert_eq!(
            folded.knocked, 2,
            "both are about her channel, so both are held"
        );
        assert_eq!(channel_follows(&alice).await, Some(1), "only bob is seated");
        let set = channel_tally(&alice, &pin_crypto::channel_id(&alice.channel_key()))
            .await
            .unwrap()
            .kinds[pin_engagement::KIND_FOLLOW]
            .records
            .clone()
            .expect("a private channel publishes who follows it, for its members");
        assert_eq!(
            set.iter().map(|r| r.actor.as_str()).collect::<Vec<_>>(),
            vec![bob.did.as_str()]
        );

        // The same for what they say: a comment held from each, and only bob's is counted.
        let subject = own_post_subject(&alice);
        for (who, at) in [
            (&bob, "2026-10-05T00:00:01.000Z"),
            (&carol, "2026-10-05T00:00:01.500Z"),
        ] {
            let comment = pin_engagement::Endorsement::sign_comment(
                &pin_derive::did_dht_seed(&who.app_key),
                &subject,
                "version-1",
                at,
                None,
                "a remark",
                Vec::new(),
                Vec::new(),
            )
            .expect("sign comment");
            crate::write_record(
                &alice.doc,
                alice.author_id,
                pin_derive::COMMENT_LOG_COLLECTION,
                &pin_derive::comment_log_rkey(&subject, &comment.comment_id(), &who.did),
                serde_json::to_vec(&comment).expect("encode"),
            )
            .await
            .expect("hold comment");
        }
        crate::engagement_once(
            &ctx,
            &alice.did,
            "2026-10-05T00:00:02.500Z".to_string(),
            true,
            false,
        )
        .await
        .expect("engagement pass");
        assert_eq!(
            channel_count(&alice, &subject, pin_engagement::KIND_COMMENT).await,
            Some(1)
        );

        crate::members::remove(
            &alice.doc,
            &alice.blobs,
            alice.author_id,
            &pin_crypto::channel_id(&alice.channel_key()),
            &bob.did,
            "2026-10-05T00:00:03.000Z",
            &Default::default(),
        )
        .await
        .expect("remove");
        // A FOLD-ONLY pass, which folds only what moved: a removal moves no record, so it is
        // the changed membership that has to bring the channel's counts round.
        crate::testnet::woken(&ctx, &alice.did, "2026-10-05T00:00:04.000Z".to_string())
            .await
            .expect("engagement pass");
        assert_eq!(
            channel_follows(&alice).await,
            None,
            "nobody seated follows it now"
        );
        assert_eq!(
            channel_count(&alice, &subject, pin_engagement::KIND_COMMENT).await,
            None,
            "nor is anything a removed member said counted"
        );
    }

    /// A SECRET CHANNEL COUNTS ITS MEMBERS' FOLLOWS, AND PUBLISHES WHO FOLLOWS FOR THEM.
    ///
    /// Secret works like Private inside (John, 2026-10-13): a member's follow is counted, and
    /// the signed set is published under the channel's content key so every member sees the
    /// others. A follow from somebody not seated is not from its audience.
    #[tokio::test]
    async fn a_secret_channel_counts_its_members_follows_and_publishes_them() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        alice
            .publishing_as(serde_json::json!({}), 1, "secret")
            .await;
        seat(&alice, &bob).await;

        let ctx = alice.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        for who in [&bob, &carol] {
            let record = follow_of(&alice, who, "2026-10-05T00:00:01.000Z");
            assert!(handler.accept_knock(&pin_rpc::hey_request(
                &serde_json::to_value(&record).expect("encode")
            )));
        }
        crate::testnet::woken(&ctx, &alice.did, "2026-10-05T00:00:02.000Z".to_string())
            .await
            .expect("engagement pass");
        assert_eq!(channel_follows(&alice).await, Some(1), "only bob is seated");
        let set = channel_tally(&alice, &pin_crypto::channel_id(&alice.channel_key()))
            .await
            .unwrap()
            .kinds[pin_engagement::KIND_FOLLOW]
            .records
            .clone()
            .expect("published for its members to see each other");
        assert_eq!(
            set.iter().map(|r| r.actor.as_str()).collect::<Vec<_>>(),
            vec![bob.did.as_str()]
        );
    }

    /// A MEMBER-TREE POINTER JUST SIGNED IS READ BACK, AND THE LOG SAYS WHAT CAME BACK.
    ///
    /// A new member waits on this pointer and nothing else, and the one live failure seen
    /// was a pointer the author recorded as signed that the DHT did not answer with. So the
    /// report names the key and the object, and tells found from absent from unreadable
    /// from a key naming some other object — the four things a log reader has to separate.
    #[tokio::test]
    async fn a_signed_member_pointer_is_read_back_and_reported() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let k = alice.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        let key = pin_channel::members_locator_key(&k).unwrap();
        let signed = "sia://sia.storage/objects/aaaa/shared#encryption_key=x";
        crate::write_published(
            &alice.doc,
            alice.author_id,
            &pin_derive::published_key(&alice.app_key),
            &pin_derive::published_members_rkey(&channel_id),
            &crate::PublishedState {
                id: String::new(),
                url: Some(signed.to_string()),
                older_id: None,
                fp: None,
            },
        )
        .await;
        let ctx = alice.engagement_ctx();
        // No waits: one read, reported, nothing signed again.
        let sink = LosingSink {
            world: world.clone(),
            lose: std::cell::Cell::new(0),
            signed: std::cell::Cell::new(0),
        };
        let report = || crate::engagement::see_pointer_through(&ctx, &sink, &channel_id, &k, &[]);

        world.make_unreachable(&key);
        let unreachable = report().await;
        world.make_reachable(&key);
        assert!(
            unreachable.starts_with(&format!("{channel_id}: signed _m at {key} naming aaaa;")),
            "{unreachable}"
        );
        assert!(
            unreachable.contains("read back: unreadable"),
            "{unreachable}"
        );

        world.put_packet(&key, Vec::new());
        assert!(report().await.ends_with("read back: absent"));

        world.put_packet(&key, pin_channel::members_records(signed));
        assert!(report().await.ends_with("read back: found"));

        world.put_packet(
            &key,
            pin_channel::members_records("sia://sia.storage/objects/bbbb/shared#k"),
        );
        assert!(report()
            .await
            .ends_with("read back: names another object bbbb"));
    }

    /// A sink whose first `lose` signatures never reach the DHT, as the one live failure's
    /// did; every signature after them lands.
    struct LosingSink {
        world: Arc<World>,
        lose: std::cell::Cell<usize>,
        signed: std::cell::Cell<usize>,
    }

    impl crate::members::MembersSink for LosingSink {
        async fn upload(&self, _: Vec<Vec<u8>>) -> Result<Vec<(String, String)>, String> {
            unreachable!("nothing is uploaded when a pointer is seen through")
        }

        async fn reclaim(&self, _: Vec<String>) {}

        async fn point(&self, channel_key: &[u8; 32], top_url: &str) -> Result<(), String> {
            self.signed.set(self.signed.get() + 1);
            if self.lose.get() > 0 {
                self.lose.set(self.lose.get() - 1);
                return Ok(());
            }
            self.world.put_packet(
                &pin_channel::members_locator_key(channel_key)?,
                pin_channel::members_records(top_url),
            );
            Ok(())
        }
    }

    /// A MEMBER POINTER THAT DOES NOT READ BACK IS SIGNED AGAIN, by the pass, until it does
    /// or the waits run out — rather than by the keep-alive half an hour later, which is
    /// what a new member waited on when a signature was lost live.
    #[tokio::test]
    async fn a_member_pointer_that_does_not_read_back_is_signed_again() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let k = alice.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        let key = pin_channel::members_locator_key(&k).unwrap();
        let signed = "sia://sia.storage/objects/aaaa/shared#encryption_key=x";
        crate::write_published(
            &alice.doc,
            alice.author_id,
            &pin_derive::published_key(&alice.app_key),
            &pin_derive::published_members_rkey(&channel_id),
            &crate::PublishedState {
                id: String::new(),
                url: Some(signed.to_string()),
                older_id: None,
                fp: None,
            },
        )
        .await;
        // The first signature, the pass's own, was lost.
        world.put_packet(&key, Vec::new());
        let ctx = alice.engagement_ctx();
        let waits = [std::time::Duration::ZERO; 3];
        let sink = |lose: usize| LosingSink {
            world: world.clone(),
            lose: std::cell::Cell::new(lose),
            signed: std::cell::Cell::new(0),
        };

        let one_lost = sink(1);
        let line =
            crate::engagement::see_pointer_through(&ctx, &one_lost, &channel_id, &k, &waits).await;
        assert!(
            line.ends_with("read back: found after 2 re-sign(s)"),
            "{line}"
        );
        assert_eq!(one_lost.signed.get(), 2);

        // Found at once: nothing signed again.
        let none_lost = sink(0);
        let line =
            crate::engagement::see_pointer_through(&ctx, &none_lost, &channel_id, &k, &waits).await;
        assert!(line.ends_with("read back: found"), "{line}");
        assert_eq!(none_lost.signed.get(), 0);

        // Never lands: it stops when the waits run out, and says so.
        world.put_packet(&key, Vec::new());
        let all_lost = sink(usize::MAX);
        let line =
            crate::engagement::see_pointer_through(&ctx, &all_lost, &channel_id, &k, &waits).await;
        assert!(
            line.ends_with("read back: absent after 3 re-sign(s)"),
            "{line}"
        );
        assert_eq!(all_lost.signed.get(), 3);
    }

    /// A KNOCK IS SEEN THROUGH TO ITS TALLY WITH NO PASS AT ALL, and leaves nothing owed.
    #[tokio::test]
    async fn a_knocked_like_is_counted_by_taking_it() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let ctx = john.engagement_ctx();

        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-10-17T00:00:01.000Z",
            None,
        )
        .expect("sign");
        assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
            .accept_knock(&pin_rpc::hey_request(&serde_json::to_value(&like).unwrap())));
        let taken = crate::take_knocks(&ctx, &john.did, "2026-10-17T00:00:02.000Z".into())
            .await
            .expect("take");

        assert_eq!((taken.knocked, taken.added), (1, 1));
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            Some(1),
            "the like is in the published tally"
        );
        assert!(
            crate::due::outstanding(&john.doc, &john.blobs, john.author_id)
                .await
                .expect("list")
                .is_empty(),
            "and nothing is left owed"
        );
    }

    /// Alice's directory as her identity pass assembles it at `at`: nothing endorsed, no
    /// comments blob.
    fn assembled_at(at: &str) -> serde_json::Value {
        let mut blob = directory("alice", &[]);
        blob["updatedAt"] = serde_json::json!(at);
        blob
    }

    /// A CRAWL MUST NOT WITHDRAW A LIKE ITS ACTOR KNOCKED BEFORE REPUBLISHING.
    ///
    /// Alice is followed, so she is crawled. She likes John's post and knocks it at once; her
    /// directory still predates the like, because her identity loop has not republished yet.
    /// A crawl landing in that gap reads her directory, finds no like, and takes it as one she
    /// withdrew.
    #[tokio::test]
    async fn a_crawl_keeps_a_like_knocked_before_its_actor_republished() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        world.publish(
            &alice.did,
            "sia://alice-dir",
            assembled_at("2026-10-17T00:00:00.000Z"),
        );
        john.follows_and_publishes(&[&alice.did]).await;
        let subject = own_post_subject(&john);
        let ctx = john.engagement_ctx();

        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-10-17T00:00:01.000Z",
            None,
        )
        .expect("sign");
        assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
            .accept_knock(&pin_rpc::hey_request(&serde_json::to_value(&like).unwrap())));
        crate::take_knocks(&ctx, &john.did, "2026-10-17T00:00:02.000Z".into())
            .await
            .expect("take");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            Some(1),
            "the knocked like is counted"
        );

        let crawled = crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:03.000Z".into(),
            true,
            false,
        )
        .await
        .expect("crawl");
        assert_eq!(crawled.withdrawn, 0, "nothing was withdrawn");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            Some(1),
            "a directory older than the like says nothing about it"
        );

        // She takes it back and republishes: a directory assembled after the like, without
        // it, does withdraw it.
        world.publish(
            &alice.did,
            "sia://alice-dir-2",
            assembled_at("2026-10-17T00:00:05.000Z"),
        );
        let crawled = crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:06.000Z".into(),
            true,
            false,
        )
        .await
        .expect("crawl");
        assert_eq!(
            crawled.withdrawn, 1,
            "a newer directory without it withdraws it"
        );
    }

    /// AND THE SAME FOR A COMMENT: her directory names no comments blob yet, which reads as
    /// "she has none", and a crawl must not take that as her withdrawing the one she knocked.
    #[tokio::test]
    async fn a_crawl_keeps_a_comment_knocked_before_its_actor_republished() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        world.publish(
            &alice.did,
            "sia://alice-dir",
            assembled_at("2026-10-17T00:00:00.000Z"),
        );
        john.follows_and_publishes(&[&alice.did]).await;
        let subject = own_post_subject(&john);
        let ctx = john.engagement_ctx();

        let comment = pin_engagement::Endorsement::sign_comment(
            &pin_derive::did_dht_seed(&alice.app_key),
            &subject,
            "version-1",
            "2026-10-17T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment");
        assert!(
            pin_rpc::HeyHandler::new(ctx.inbox.clone()).accept_knock(&pin_rpc::hey_request(
                &serde_json::to_value(&comment).unwrap()
            ))
        );
        crate::take_knocks(&ctx, &john.did, "2026-10-17T00:00:02.000Z".into())
            .await
            .expect("take");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_COMMENT).await,
            Some(1),
            "the knocked comment is counted"
        );

        let crawled = crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:03.000Z".into(),
            true,
            false,
        )
        .await
        .expect("crawl");
        assert_eq!(crawled.comments.withdrawn, 0, "nothing was withdrawn");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_COMMENT).await,
            Some(1),
            "a directory older than the comment says nothing about it"
        );

        // She takes it back and republishes: a directory assembled after the comment, without
        // it, does withdraw it.
        world.publish(
            &alice.did,
            "sia://alice-dir-2",
            assembled_at("2026-10-17T00:00:05.000Z"),
        );
        let crawled = crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:06.000Z".into(),
            true,
            false,
        )
        .await
        .expect("crawl");
        assert_eq!(
            crawled.comments.withdrawn, 1,
            "a newer directory without it withdraws it"
        );
    }

    /// A FOLD AN INSTANCE LEFT OWED IS FINISHED BY THE NEXT ONE THAT LOOKS.
    ///
    /// The record is held and its subject marked, as an instance that died before folding
    /// would leave them. Nothing is knocked, so only the mark can bring the count up.
    #[tokio::test]
    async fn a_fold_left_owed_is_finished_with_nothing_knocked() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let ctx = john.engagement_ctx();

        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-10-17T00:00:01.000Z",
            None,
        )
        .expect("sign");
        crate::due::mark(
            &john.doc,
            john.author_id,
            &subject,
            "2026-10-17T00:00:01.500Z",
            "an instance that died",
        )
        .await
        .expect("mark");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            &pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_LIKE, &alice.did),
            serde_json::to_vec(&like).unwrap(),
        )
        .await
        .expect("hold");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            None
        );

        let taken = crate::take_knocks(&ctx, &john.did, "2026-10-17T00:00:02.000Z".into())
            .await
            .expect("take");
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            Some(1),
            "the owed fold ran"
        );
        assert_eq!(
            (taken.knocks_taken, taken.owed, taken.owed_left),
            (true, 1, 0),
            "and the report says it finished one owed fold"
        );
        assert!(
            crate::due::outstanding(&john.doc, &john.blobs, john.author_id)
                .await
                .expect("list")
                .is_empty()
        );
    }

    /// AN ORDINARY PASS FINISHES AN OWED FOLD TOO — which is how a mark that synced in from
    /// another of this identity's instances is picked up with nothing knocked here.
    #[tokio::test]
    async fn a_pass_finishes_a_fold_another_instance_left_owed() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let ctx = john.engagement_ctx();
        // The pass a start runs, which settles the marks a first pass refolds everything for.
        crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:00.000Z".into(),
            false,
            false,
        )
        .await
        .expect("first pass");

        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&alice.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-10-17T00:00:01.000Z",
            None,
        )
        .expect("sign");
        crate::due::mark(
            &john.doc,
            john.author_id,
            &subject,
            "2026-10-17T00:00:01.500Z",
            "another instance",
        )
        .await
        .expect("mark");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            &pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_LIKE, &alice.did),
            serde_json::to_vec(&like).unwrap(),
        )
        .await
        .expect("hold");

        let pass = crate::engagement_once(
            &ctx,
            &john.did,
            "2026-10-17T00:00:02.000Z".into(),
            false,
            false,
        )
        .await
        .expect("pass");
        assert_eq!(
            (pass.knocks_taken, pass.owed),
            (false, 1),
            "a pass, finishing one owed fold"
        );
        assert_eq!(
            channel_count(&john, &subject, pin_engagement::KIND_LIKE).await,
            Some(1)
        );
        assert!(
            crate::due::outstanding(&john.doc, &john.blobs, john.author_id)
                .await
                .expect("list")
                .is_empty()
        );
    }

    /// A MEMBER WHO LEAVES IS TAKEN OUT OF EVERY COUNT IN THE CHANNEL AT ONCE, not only out
    /// of the follow they withdrew: their like on a post goes with them, though nothing was
    /// knocked about the post.
    #[tokio::test]
    async fn leaving_by_knock_recounts_the_channels_other_subjects() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        alice.publishing_private(serde_json::json!({})).await;
        seat(&alice, &bob).await;
        let channel_id = pin_crypto::channel_id(&alice.channel_key());
        let post = own_post_subject(&alice);
        let bob_seed = pin_derive::did_dht_seed(&bob.app_key);
        let ctx = alice.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock = |value: serde_json::Value| {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        };
        crate::testnet::woken(&ctx, &alice.did, "2026-10-05T00:00:00.500Z".into())
            .await
            .expect("the pass a start runs");

        knock(serde_json::to_value(follow_of(&alice, &bob, "2026-10-05T00:00:01.000Z")).unwrap());
        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign(
                    &bob_seed,
                    pin_engagement::KIND_LIKE,
                    &post,
                    "version-1",
                    "2026-10-05T00:00:01.000Z",
                    None,
                )
                .unwrap(),
            )
            .unwrap(),
        );
        crate::take_knocks(&ctx, &alice.did, "2026-10-05T00:00:02.000Z".into())
            .await
            .expect("take");
        assert_eq!(
            channel_count(&alice, &post, pin_engagement::KIND_LIKE).await,
            Some(1)
        );

        knock(
            serde_json::to_value(
                pin_engagement::Retraction::sign(
                    &bob_seed,
                    pin_engagement::KIND_FOLLOW,
                    &channel_id,
                    "2026-10-05T00:00:03.000Z",
                )
                .unwrap(),
            )
            .unwrap(),
        );
        let left = crate::take_knocks(&ctx, &alice.did, "2026-10-05T00:00:04.000Z".into())
            .await
            .expect("take");
        assert_eq!(left.members_left, 1);
        assert_eq!(
            channel_count(&alice, &post, pin_engagement::KIND_LIKE).await,
            None,
            "his like left with him"
        );
    }

    /// WITHDRAWING A FOLLOW OF A PRIVATE CHANNEL IS LEAVING IT.
    ///
    /// Following and membership are one relation there, so a knocked withdrawal of a held
    /// follow takes the member's seat away — which rotates the channel's key past them. Only
    /// a withdrawal the author can apply does: one of a follow it holds. Withdrawing anything
    /// else, a like say, leaves the seat alone.
    #[tokio::test]
    async fn a_withdrawn_follow_of_a_private_channel_removes_the_seat() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        alice.publishing_private(serde_json::json!({})).await;
        seat(&alice, &bob).await;
        let channel_id = pin_crypto::channel_id(&alice.channel_key());
        let ctx = alice.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock =
            |value: serde_json::Value| assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        let pass = |at: &'static str| async {
            crate::testnet::woken(&ctx, &alice.did, at.to_string())
                .await
                .expect("engagement pass")
        };
        let standing = || async {
            crate::members::roster(&alice.doc, &alice.blobs, alice.author_id, &channel_id)
                .await
                .unwrap()
                .into_iter()
                .filter(|s| s.removed_at.is_none())
                .map(|s| s.did)
                .collect::<Vec<_>>()
        };
        let bob_seed = pin_derive::did_dht_seed(&bob.app_key);
        // The pass a start runs, which records the standing membership.
        pass("2026-10-05T00:00:00.500Z").await;

        knock(serde_json::to_value(follow_of(&alice, &bob, "2026-10-05T00:00:01.000Z")).unwrap());
        let post = own_post_subject(&alice);
        let like = pin_engagement::Endorsement::sign(
            &bob_seed,
            pin_engagement::KIND_LIKE,
            &post,
            "version-1",
            "2026-10-05T00:00:01.000Z",
            None,
        )
        .unwrap();
        knock(serde_json::to_value(&like).unwrap());
        pass("2026-10-05T00:00:02.000Z").await;
        assert_eq!(
            pass("2026-10-05T00:00:02.500Z").await.folded,
            0,
            "an unchanged membership folds nothing again"
        );

        let unlike = pin_engagement::Retraction::sign(
            &bob_seed,
            pin_engagement::KIND_LIKE,
            &post,
            "2026-10-05T00:00:03.000Z",
        )
        .unwrap();
        knock(serde_json::to_value(&unlike).unwrap());
        let unliked = pass("2026-10-05T00:00:04.000Z").await;
        assert_eq!(unliked.retractions_applied, 1);
        assert_eq!(unliked.members_left, 0, "an unlike is not leaving");
        assert_eq!(standing().await, vec![bob.did.clone()]);

        let unfollow = pin_engagement::Retraction::sign(
            &bob_seed,
            pin_engagement::KIND_FOLLOW,
            &channel_id,
            "2026-10-05T00:00:05.000Z",
        )
        .unwrap();
        knock(serde_json::to_value(&unfollow).unwrap());
        let left = pass("2026-10-05T00:00:06.000Z").await;
        assert_eq!(left.members_left, 1);
        assert!(standing().await.is_empty());
    }

    /// A MEMBER'S FOLLOW IS FOUND IN THEIR DIRECTORY, boxed to the author.
    ///
    /// The crawl's half of delivery, for a follow whose knock never landed: the record rides
    /// in the follower's world-readable directory sealed to the channel's author, so only the
    /// author can tell it is there or what it is about.
    #[tokio::test]
    async fn a_members_boxed_follow_is_read_from_their_directory() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        alice
            .publishing_private(serde_json::json!({ "handleFollows": [bob.did] }))
            .await;
        seat(&alice, &bob).await;

        let record = follow_of(&alice, &bob, "2026-10-05T00:00:01.000Z");
        let boxed = pin_crypto::seal_to(
            &pin_crypto::enc_public(&pin_derive::enc_key_seed(&alice.app_key)),
            &serde_json::to_vec(&record).expect("encode"),
        )
        .expect("seal");
        world.publish(
            &bob.did,
            "sia://bob-directory",
            serde_json::json!({
                "version": crate::DIRECTORY_DOC_VERSION,
                "endorsements": [{ crate::identity::BOXED_FIELD: pin_crypto::b64_encode(&boxed) }],
            }),
        );

        crate::engagement_once(
            &alice.engagement_ctx(),
            &alice.did,
            "2026-10-05T00:00:02.000Z".into(),
            true,
            false,
        )
        .await
        .expect("engagement pass");
        assert_eq!(channel_follows(&alice).await, Some(1));
    }

    /// A FOLLOW OF A PERSON IS COUNTED ON THE PERSON, and a withdrawal takes it back out.
    ///
    /// The person is a subject of their own — even one who has published nothing — and the
    /// fold files their follows in the person tally, since a person has no channel doc.
    #[tokio::test]
    async fn a_knocked_person_follow_is_counted_and_withdrawn() {
        let world = World::new();
        let alice = Identity::new(&world, 1).await;
        let bob = Identity::new(&world, 2).await;
        alice.follows(&[]).await;
        let bob_seed = pin_derive::did_dht_seed(&bob.app_key);

        let ctx = alice.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let pass = |at: &'static str| {
            let ctx = &ctx;
            let did = alice.did.clone();
            async move {
                crate::testnet::woken(ctx, &did, at.to_string())
                    .await
                    .expect("engagement pass")
            }
        };

        let follow = pin_engagement::Endorsement::sign_person_follow(
            &bob_seed,
            &alice.did,
            "2026-09-12T00:00:01.000Z",
        )
        .expect("sign");
        assert!(handler.accept_knock(&pin_rpc::hey_request(
            &serde_json::to_value(&follow).expect("encode")
        )));
        assert_eq!(pass("2026-09-12T00:00:02.000Z").await.knocked, 1);
        let tally = crate::engagement::read_person_tally(&alice.doc, &alice.blobs, alice.author_id)
            .await
            .expect("a person tally");
        assert_eq!(tally.kinds[pin_engagement::KIND_FOLLOW].count, 1);
        assert_eq!(
            tally.kinds[pin_engagement::KIND_FOLLOW].sample_actors,
            vec![bob.did.clone()]
        );

        let unfollow = pin_engagement::Retraction::sign(
            &bob_seed,
            pin_engagement::KIND_FOLLOW,
            &alice.did,
            "2026-09-12T00:00:03.000Z",
        )
        .expect("sign");
        assert!(handler.accept_knock(&pin_rpc::hey_request(
            &serde_json::to_value(&unfollow).expect("encode")
        )));
        assert_eq!(
            pass("2026-09-12T00:00:04.000Z").await.retractions_applied,
            1
        );
        assert!(
            crate::engagement::read_person_tally(&alice.doc, &alice.blobs, alice.author_id)
                .await
                .is_none(),
            "nobody follows her now, so there is no tally rather than a zero"
        );
    }

    /// A KNOCK TURNED AWAY SAYS WHICH IT WAS AND WHY.
    ///
    /// Nothing goes back to the sender and the sender never sends it again, so the pass's
    /// own report is the only trace a turned-away knock leaves. A like and a comment on
    /// something john does not host, and a like whose signature no longer matches it, each
    /// leave a line naming the lane, the verdict, the record and who sent it.
    #[tokio::test]
    async fn a_knock_turned_away_says_which_and_why() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let seed = pin_derive::did_dht_seed(&alice.app_key);
        let elsewhere = "notapostjohnhosts";
        let like = |subject: &str| {
            pin_engagement::Endorsement::sign(
                &seed,
                pin_engagement::KIND_LIKE,
                subject,
                "v1",
                "2026-09-12T00:00:01.000Z",
                None,
            )
            .expect("sign like")
        };
        let mut forged = like(&own_post_subject(&john));
        forged.created_at = "2026-09-12T00:00:09.000Z".to_string();
        let comment = pin_engagement::Endorsement::sign_comment(
            &seed,
            elsewhere,
            "v1",
            "2026-09-12T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment");

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        for value in [
            serde_json::to_value(like(elsewhere)).unwrap(),
            serde_json::to_value(&comment).unwrap(),
            serde_json::to_value(&forged).unwrap(),
        ] {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        }
        let pass = crate::testnet::woken(&ctx, &john.did, "2026-09-12T00:00:02.000Z".to_string())
            .await
            .expect("engagement pass");

        let lines = pass.turned_away.join("\n");
        let actor = &alice.did;
        assert!(
            lines.contains(&format!("knock not ours: like on {elsewhere} from {actor}")),
            "{lines}"
        );
        assert!(
            lines.contains(&format!(
                "comment not ours: comment on {elsewhere} from {actor}"
            )),
            "{lines}"
        );
        assert!(
            lines.contains("knock rejected: like on") && lines.contains(&format!("from {actor}: ")),
            "a rejection carries what verification said: {lines}"
        );
        assert_eq!(pass.turned_away.len(), 3, "{lines}");
    }

    /// A BLOCK TAKES ITS PERSON OUT OF EVERY COUNT AT ONCE, AND AN UNBLOCK PUTS THEM BACK.
    ///
    /// Alice likes john's post, comments on it and follows him; then john blocks her. A block
    /// moves no record, so nothing would mark those subjects for a fold-only pass — the block
    /// fingerprint is what does, and the very next one takes her like, her comment and her
    /// follow out. Her records stay held, which is what lets an unblock put her back with no
    /// network at all. A pass after the block with nothing new folds nothing, so the mark is
    /// what stops a block re-folding everything forever.
    #[tokio::test]
    async fn a_block_folds_its_person_out_of_every_count_and_an_unblock_back_in() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let channel_id = pin_crypto::channel_id(&john.channel_key());
        let alice_seed = pin_derive::did_dht_seed(&alice.app_key);

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock = |value: serde_json::Value| {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        };
        let pass = |at: &'static str| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                crate::testnet::woken(ctx, &did, at.to_string())
                    .await
                    .expect("engagement pass")
            }
        };
        // What john publishes about alice: her like on the post, her comment in its
        // conversation, and her follow on his person tally.
        let counts = || {
            let (ctx, john, subject, channel_id) = (&ctx, &john, &subject, &channel_id);
            async move {
                let channel_doc = crate::engagement::open_channel_doc(ctx, channel_id)
                    .await
                    .expect("channel doc");
                let k = john.channel_key();
                let sealing = crate::doc_sealing(pin_channel::author_sealing(&john.app_key, &k));
                let likes = crate::engagement::read_tally(ctx, &channel_doc, &sealing, subject)
                    .await
                    .and_then(|t| t.kinds.get(pin_engagement::KIND_LIKE).map(|k| k.count))
                    .unwrap_or(0);
                let comments =
                    crate::engagement::read_conversation(ctx, &channel_doc, &sealing, subject)
                        .await
                        .map(|c| c.comments.len())
                        .unwrap_or(0);
                let follows =
                    crate::engagement::read_person_tally(&john.doc, &john.blobs, john.author_id)
                        .await
                        .map(|t| t.kinds[pin_engagement::KIND_FOLLOW].count)
                        .unwrap_or(0);
                (likes, comments, follows)
            }
        };

        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign(
                    &alice_seed,
                    pin_engagement::KIND_LIKE,
                    &subject,
                    "version-1",
                    "2026-09-12T00:00:01.000Z",
                    None,
                )
                .expect("sign like"),
            )
            .unwrap(),
        );
        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign_comment(
                    &alice_seed,
                    &subject,
                    "version-1",
                    "2026-09-12T00:00:01.000Z",
                    None,
                    "a remark",
                    Vec::new(),
                    Vec::new(),
                )
                .expect("sign comment"),
            )
            .unwrap(),
        );
        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign_person_follow(
                    &alice_seed,
                    &john.did,
                    "2026-09-12T00:00:01.000Z",
                )
                .expect("sign follow"),
            )
            .unwrap(),
        );
        pass("2026-09-12T00:00:02.000Z").await;
        assert_eq!(counts().await, (1, 1, 1), "alice is counted");

        crate::moderation::block(
            &john.doc,
            &john.blobs,
            john.author_id,
            &alice.did,
            "2026-09-12T00:00:03.000Z",
            &crate::moderation::Undo::default(),
        )
        .await
        .expect("block");
        assert!(
            pass("2026-09-12T00:00:04.000Z").await.folded > 0,
            "a fold-only pass refolds"
        );
        assert_eq!(counts().await, (0, 0, 0), "alice is out of every count");
        // Her comment's place is kept, by address alone, so the replies under it can still
        // be reached: the conversation names no author and carries no words for it.
        let her_comment = pin_engagement::Endorsement::sign_comment(
            &alice_seed,
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment")
        .comment_id();
        let withheld = || {
            let (ctx, john, subject, channel_id) = (&ctx, &john, &subject, &channel_id);
            async move {
                let channel_doc = crate::engagement::open_channel_doc(ctx, channel_id)
                    .await
                    .expect("channel doc");
                let k = john.channel_key();
                let sealing = crate::doc_sealing(pin_channel::author_sealing(&john.app_key, &k));
                crate::engagement::read_conversation(ctx, &channel_doc, &sealing, subject)
                    .await
                    .map(|c| c.withheld)
                    .unwrap_or_default()
            }
        };
        assert_eq!(
            withheld().await,
            vec![pin_engagement::WithheldComment {
                id: her_comment,
                created_at: "2026-09-12T00:00:01.000Z".to_string(),
            }],
        );
        assert_eq!(
            pass("2026-09-12T00:00:05.000Z").await.folded,
            0,
            "and the block is folded once, not on every pass"
        );

        crate::moderation::unblock(&john.doc, john.author_id, &alice.did)
            .await
            .expect("unblock");
        pass("2026-09-12T00:00:06.000Z").await;
        assert_eq!(
            counts().await,
            (1, 1, 1),
            "alice is back, from what was held"
        );
        assert!(withheld().await.is_empty(), "and her placeholder with her");
    }

    /// WHILE A BLOCK STANDS NOTHING ITS PERSON ADDS IS TAKEN IN, BUT WHAT THEY TAKE BACK IS.
    ///
    /// Alice likes john's post, and he blocks her. Her comment, her follow and a pointer at a
    /// post of hers are then dropped unwritten — so an unblock brings back what was held when
    /// the block was made and nothing from after. Her withdrawal of the like does land: it
    /// only shrinks what an unblock would bring back, and ignoring it would return a like she
    /// had taken back.
    #[tokio::test]
    async fn a_block_drops_what_its_person_adds_and_keeps_what_they_withdraw() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let alice_seed = pin_derive::did_dht_seed(&alice.app_key);

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock = |value: serde_json::Value| {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        };
        let pass = |at: &'static str| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                crate::testnet::woken(ctx, &did, at.to_string())
                    .await
                    .expect("engagement pass")
            }
        };
        let held = |collection: &'static str| {
            let john = &john;
            let alice = alice.did.clone();
            async move {
                crate::list_rkeys(&john.doc, john.author_id, collection)
                    .await
                    .expect("list")
                    .into_iter()
                    .filter(|k| k.contains(alice.as_str()))
                    .count()
            }
        };
        let likes = || {
            let (ctx, john, subject) = (&ctx, &john, &subject);
            async move {
                let channel_id = pin_crypto::channel_id(&john.channel_key());
                let channel_doc = crate::engagement::open_channel_doc(ctx, &channel_id)
                    .await
                    .expect("channel doc");
                let k = john.channel_key();
                let sealing = crate::doc_sealing(pin_channel::author_sealing(&john.app_key, &k));
                crate::engagement::read_tally(ctx, &channel_doc, &sealing, subject)
                    .await
                    .and_then(|t| t.kinds.get(pin_engagement::KIND_LIKE).map(|k| k.count))
                    .unwrap_or(0)
            }
        };

        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign(
                    &alice_seed,
                    pin_engagement::KIND_LIKE,
                    &subject,
                    "version-1",
                    "2026-09-12T00:00:01.000Z",
                    None,
                )
                .expect("sign like"),
            )
            .unwrap(),
        );
        pass("2026-09-12T00:00:02.000Z").await;
        assert_eq!(held(pin_derive::ENGAGEMENT_LOG_COLLECTION).await, 1);

        crate::moderation::block(
            &john.doc,
            &john.blobs,
            john.author_id,
            &alice.did,
            "2026-09-12T00:00:03.000Z",
            &crate::moderation::Undo::default(),
        )
        .await
        .expect("block");

        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign_comment(
                    &alice_seed,
                    &subject,
                    "version-1",
                    "2026-09-12T00:00:04.000Z",
                    None,
                    "a remark",
                    Vec::new(),
                    Vec::new(),
                )
                .expect("sign comment"),
            )
            .unwrap(),
        );
        knock(
            serde_json::to_value(
                pin_engagement::Endorsement::sign_person_follow(
                    &alice_seed,
                    &john.did,
                    "2026-09-12T00:00:04.000Z",
                )
                .expect("sign follow"),
            )
            .unwrap(),
        );
        knock(crate::mentions::pointer_knock(
            &pin_engagement::SubjectRef {
                did_dht: alice.did.clone(),
                channel_id: pin_crypto::channel_id(&alice.channel_key()),
                published_at: Some("2026-09-12T00:00:04.000Z".to_string()),
                attachment: None,
            },
        ));
        let during = pass("2026-09-12T00:00:05.000Z").await;
        assert_eq!(during.held_back, 1, "her follow");
        assert_eq!(during.comments.held_back, 1, "her comment");
        assert_eq!(during.mentions.held_back, 1, "her pointer");
        assert_eq!(
            held(pin_derive::ENGAGEMENT_LOG_COLLECTION).await,
            1,
            "only the like from before the block"
        );
        assert_eq!(held(pin_derive::COMMENT_LOG_COLLECTION).await, 0);
        assert!(
            crate::list_rkeys(
                &john.doc,
                john.author_id,
                pin_derive::MENTION_PENDING_COLLECTION
            )
            .await
            .expect("list")
            .is_empty(),
            "the pointer is not even parked"
        );

        knock(
            serde_json::to_value(
                pin_engagement::Retraction::sign(
                    &alice_seed,
                    pin_engagement::KIND_LIKE,
                    &subject,
                    "2026-09-12T00:00:06.000Z",
                )
                .expect("sign withdrawal"),
            )
            .unwrap(),
        );
        assert_eq!(
            pass("2026-09-12T00:00:07.000Z").await.retractions_applied,
            1,
            "her withdrawal lands through the block"
        );
        assert_eq!(held(pin_derive::ENGAGEMENT_LOG_COLLECTION).await, 0);

        crate::moderation::unblock(&john.doc, john.author_id, &alice.did)
            .await
            .expect("unblock");
        pass("2026-09-12T00:00:08.000Z").await;
        assert_eq!(likes().await, 0, "the like she took back stays gone");
        assert_eq!(held(pin_derive::COMMENT_LOG_COLLECTION).await, 0);
        assert_eq!(held(pin_derive::ENGAGEMENT_LOG_COLLECTION).await, 0);
    }

    /// A RECORD SOMEBODY ELSE MADE IS STAMPED ONCE, WHEN AND WHERE IT WAS FIRST HELD.
    ///
    /// Both lanes, because both decide what Activity will show: a like and a comment knocked
    /// in are each stamped with this instance and the pass that took them; a newer version
    /// of the like keeps the first stamp, since it is the same thing arriving again rather
    /// than something new; john's own pin is held with no receipt, being nothing he needs
    /// telling about; and a withdrawal takes the receipt with the record.
    #[tokio::test]
    async fn a_record_first_held_is_stamped_once_and_released_with_its_receipt() {
        use crate::receipts::{receipt_of, Receipt};
        use pin_derive::{COMMENT_LOG_COLLECTION as COMMENTS, ENGAGEMENT_LOG_COLLECTION as LOG};

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let alice_seed = pin_derive::did_dht_seed(&alice.app_key);

        let own_pin = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&john.app_key),
            pin_engagement::KIND_PIN,
            &subject,
            "version-1",
            "2026-09-12T00:00:00.000Z",
            None,
        )
        .expect("sign");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, &subject),
            serde_json::to_vec(&own_pin).expect("encode"),
        )
        .await
        .expect("write endorsement");

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock = |value: serde_json::Value| {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        };
        let pass = |at: &'static str| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                crate::testnet::woken(ctx, &did, at.to_string())
                    .await
                    .expect("engagement pass")
            }
        };
        let receipt = |collection: &'static str, rkey: String| {
            let john = &john;
            async move { receipt_of(&john.doc, &john.blobs, john.author_id, collection, &rkey).await }
        };
        let like = |version: &str, at: &str| {
            pin_engagement::Endorsement::sign(
                &alice_seed,
                pin_engagement::KIND_LIKE,
                &subject,
                version,
                at,
                None,
            )
            .expect("sign like")
        };
        let like_key =
            pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_LIKE, &alice.did);
        let own_key =
            pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_PIN, &john.did);

        let comment = pin_engagement::Endorsement::sign_comment(
            &alice_seed,
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment");
        let comment_key = pin_derive::comment_log_rkey(&subject, &comment.comment_id(), &alice.did);

        // His own pin is taken in by a pass, as the write to `endorse` wakes one.
        pass("2026-09-12T00:00:00.500Z").await;
        knock(serde_json::to_value(like("version-1", "2026-09-12T00:00:01.000Z")).unwrap());
        knock(serde_json::to_value(&comment).unwrap());
        pass("2026-09-12T00:00:02.000Z").await;

        let first = Some(Receipt {
            instance: TEST_INSTANCE.to_string(),
            at: "2026-09-12T00:00:02.000Z".to_string(),
            mention: false,
        });
        assert_eq!(
            receipt(LOG, like_key.clone()).await,
            first,
            "the like is stamped"
        );
        assert_eq!(
            receipt(COMMENTS, comment_key.clone()).await,
            first,
            "and the comment"
        );
        assert!(
            crate::read_record(&john.doc, &john.blobs, john.author_id, LOG, &own_key)
                .await
                .expect("read")
                .is_some(),
            "his own pin is held, or the next assertion says nothing",
        );
        assert_eq!(
            receipt(LOG, own_key).await,
            None,
            "his own pin is not stamped"
        );

        knock(serde_json::to_value(like("version-2", "2026-09-12T00:00:03.000Z")).unwrap());
        pass("2026-09-12T00:00:04.000Z").await;
        assert_eq!(
            receipt(LOG, like_key.clone()).await,
            first,
            "a newer version of the like keeps the first stamp",
        );

        knock(
            serde_json::to_value(
                pin_engagement::Retraction::sign(
                    &alice_seed,
                    pin_engagement::KIND_LIKE,
                    &subject,
                    "2026-09-12T00:00:05.000Z",
                )
                .expect("sign"),
            )
            .unwrap(),
        );
        knock(
            serde_json::to_value(
                pin_engagement::Retraction::sign_comment_withdrawal(
                    &alice_seed,
                    &subject,
                    "2026-09-12T00:00:05.000Z",
                    &comment.comment_id(),
                )
                .expect("sign"),
            )
            .unwrap(),
        );
        let withdrawn = pass("2026-09-12T00:00:06.000Z").await;
        assert_eq!(
            (withdrawn.retractions_applied, withdrawn.comments.retracted),
            (1, 1),
            "both withdrawals land, or the receipts below are gone for another reason",
        );
        assert_eq!(
            receipt(LOG, like_key).await,
            None,
            "the like's receipt goes with it"
        );
        assert_eq!(
            receipt(COMMENTS, comment_key).await,
            None,
            "and the comment's"
        );
    }

    /// AN ENTRY WHOSE BYTES HAVE NOT ARRIVED IS HELD, AND DOES NOT STOP THE PASS.
    ///
    /// iroh-docs syncs an entry ahead of its content, so another of john's instances can
    /// leave him an entry here with nothing behind it yet, and the instance holding the bytes
    /// may then go away. Two such entries: alice's like, which the pass must rewrite from the
    /// copy she knocked and stamp with nothing, since the instance that took it in stamped
    /// it; and the receipt of her comment, which must be left alone rather than replaced,
    /// being that other instance's stamp. Bounded by a timeout, because the failure this
    /// guards against could as easily be a wait as an error.
    #[tokio::test]
    async fn an_entry_whose_bytes_have_not_arrived_is_held_and_the_pass_goes_on() {
        use crate::receipts::receipt_of;
        use pin_derive::{COMMENT_LOG_COLLECTION as COMMENTS, ENGAGEMENT_LOG_COLLECTION as LOG};

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;
        let subject = own_post_subject(&john);
        let alice_seed = pin_derive::did_dht_seed(&alice.app_key);

        let like = pin_engagement::Endorsement::sign(
            &alice_seed,
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
        )
        .expect("sign like");
        let comment = pin_engagement::Endorsement::sign_comment(
            &alice_seed,
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment");
        let like_key =
            pin_derive::engagement_log_rkey(&subject, pin_engagement::KIND_LIKE, &alice.did);
        let comment_key = pin_derive::comment_log_rkey(&subject, &comment.comment_id(), &alice.did);
        let comment_receipt = pin_derive::receipt_rkey(COMMENTS, &comment_key);

        let missing = iroh_blobs::Hash::new(b"bytes another instance never sent");
        for (collection, rkey) in [
            (LOG, like_key.as_str()),
            (pin_derive::RECEIPT_COLLECTION, comment_receipt.as_str()),
        ] {
            john.doc
                .set_hash(
                    john.author_id,
                    pin_derive::record_key(collection, rkey),
                    missing,
                    32,
                )
                .await
                .expect("an entry with no content");
        }

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        for value in [
            serde_json::to_value(&like).unwrap(),
            serde_json::to_value(&comment).unwrap(),
        ] {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        }
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            crate::testnet::woken(&ctx, &john.did, "2026-09-12T00:00:02.000Z".to_string()),
        )
        .await
        .expect("the pass finishes rather than waiting on bytes")
        .expect("the pass succeeds");

        assert_eq!(
            crate::read_record(&john.doc, &john.blobs, john.author_id, LOG, &like_key)
                .await
                .expect("the like reads now"),
            Some(serde_json::to_vec(&like).unwrap()),
            "rewritten from the copy she knocked",
        );
        assert_eq!(
            receipt_of(&john.doc, &john.blobs, john.author_id, LOG, &like_key).await,
            None,
            "and stamped with nothing: the instance that took it in did that",
        );
        assert!(
            crate::read_record(
                &john.doc,
                &john.blobs,
                john.author_id,
                COMMENTS,
                &comment_key
            )
            .await
            .expect("read")
            .is_some(),
            "her comment is held",
        );
        let receipt_entry = john
            .doc
            .get_exact(
                john.author_id,
                pin_derive::record_key(pin_derive::RECEIPT_COLLECTION, &comment_receipt),
                false,
            )
            .await
            .expect("read")
            .expect("a receipt entry");
        assert_eq!(
            receipt_entry.content_hash(),
            missing,
            "the other instance's receipt is left standing rather than replaced",
        );
    }

    /// ACTIVITY LEAVES OUT ANYBODY MUTED OR BLOCKED, AND A MUTED CHANNEL'S MENTIONS.
    ///
    /// From the list and from the unread count alike, since both are derived from one set;
    /// and a mute lifted brings its items straight back, nothing having been thrown away.
    #[tokio::test]
    async fn activity_leaves_out_the_muted_and_the_blocked() {
        use crate::activity::activity_page;
        use crate::receipts::Receipt;

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let bob = Identity::new(&world, 3).await;
        let carol = Identity::new(&world, 4).await;
        let dave = Identity::new(&world, 5).await;
        let post = own_post_subject(&john);
        let seed = |who: &Identity| pin_derive::did_dht_seed(&who.app_key);
        let (doc, blobs, me) = (&john.doc, &john.blobs, john.author_id);
        let receipt = serde_json::to_vec(&Receipt {
            instance: TEST_INSTANCE.to_string(),
            at: "2026-09-12T00:00:02.000Z".to_string(),
            mention: false,
        })
        .unwrap();
        let hold = |collection: &'static str, rkey: String, value: Vec<u8>| {
            let receipt = receipt.clone();
            async move {
                crate::write_record(doc, me, collection, &rkey, value)
                    .await
                    .unwrap();
                crate::write_record(
                    doc,
                    me,
                    pin_derive::RECEIPT_COLLECTION,
                    &pin_derive::receipt_rkey(collection, &rkey),
                    receipt,
                )
                .await
                .unwrap();
            }
        };
        for who in [&alice, &bob] {
            let like = pin_engagement::Endorsement::sign(
                &seed(who),
                pin_engagement::KIND_LIKE,
                &post,
                "version-1",
                "2026-09-12T00:00:01.000Z",
                None,
            )
            .unwrap();
            hold(
                pin_derive::ENGAGEMENT_LOG_COLLECTION,
                pin_derive::engagement_log_rkey(&post, pin_engagement::KIND_LIKE, &who.did),
                serde_json::to_vec(&like).unwrap(),
            )
            .await;
        }
        // Alice comments as well as liking, so her mute has the comment lane to reach too.
        for who in [&alice, &carol] {
            let comment = pin_engagement::Endorsement::sign_comment(
                &seed(who),
                &post,
                "version-1",
                "2026-09-12T00:00:01.000Z",
                None,
                "a remark",
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
            hold(
                pin_derive::COMMENT_LOG_COLLECTION,
                pin_derive::comment_log_rkey(&post, &comment.comment_id(), &who.did),
                serde_json::to_vec(&comment).unwrap(),
            )
            .await;
        }
        let daves_channel = pin_crypto::channel_id(&dave.channel_key());
        let daves_post = pin_engagement::SubjectRef {
            did_dht: dave.did.clone(),
            channel_id: daves_channel.clone(),
            published_at: Some("2026-09-12T00:00:01.000Z".to_string()),
            attachment: None,
        };
        hold(
            pin_derive::MENTION_COLLECTION,
            pin_derive::mention_rkey(
                &daves_channel,
                &pin_crypto::engagement_subject(&daves_channel, "2026-09-12T00:00:01.000Z"),
                &dave.did,
            ),
            serde_json::to_vec(&daves_post).unwrap(),
        )
        .await;

        let actors = || async {
            let page = activity_page(doc, blobs, me, &john.did, 0, 10)
                .await
                .expect("activity");
            let mut actors: Vec<String> = page.items.into_iter().map(|i| i.actor).collect();
            actors.sort();
            (actors, page.unread)
        };
        let all = |dids: &[&str]| {
            let mut v: Vec<String> = dids.iter().map(|d| d.to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(
            actors().await,
            (
                all(&[&alice.did, &alice.did, &bob.did, &carol.did, &dave.did]),
                5
            )
        );

        let at = "2026-09-12T00:00:03.000Z";
        crate::moderation::mute_person(doc, blobs, me, &alice.did, at)
            .await
            .unwrap();
        crate::moderation::block(
            doc,
            blobs,
            me,
            &bob.did,
            at,
            &crate::moderation::Undo::default(),
        )
        .await
        .unwrap();
        crate::moderation::mute_channel(doc, blobs, me, &daves_channel, at)
            .await
            .unwrap();
        assert_eq!(
            actors().await,
            (all(&[&carol.did]), 1),
            "only carol's is left"
        );

        crate::moderation::unmute_person(doc, me, &alice.did)
            .await
            .unwrap();
        assert_eq!(
            actors().await,
            (all(&[&alice.did, &alice.did, &carol.did]), 3),
            "an unmute brings alice back"
        );
    }

    /// ACTIVITY LISTS WHAT WAS DONE TO YOU, NEWEST FIRST, AND READS UNREAD OFF THE MARKS.
    ///
    /// John posts and comments on his own post. Alice likes the post and comments on it; bob
    /// likes john's comment and alice's. What reaches john's list is alice's like, alice's
    /// comment and bob's like of HIS comment — not bob's like of hers, which john holds only
    /// because he hosts it, and not john's own pin or comment. A like held from before
    /// receipts existed is listed as read; a receipt still syncing makes its item unread;
    /// and marking what a page showed reads it all.
    #[tokio::test]
    async fn activity_lists_what_was_done_to_you_and_reads_unread_off_the_marks() {
        use crate::activity::activity_page;

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let bob = Identity::new(&world, 3).await;
        let carol = Identity::new(&world, 4).await;
        john.follows_and_publishes(&[]).await;
        let post = own_post_subject(&john);
        let seed = |who: &Identity| pin_derive::did_dht_seed(&who.app_key);

        let own_pin = pin_engagement::Endorsement::sign(
            &seed(&john),
            pin_engagement::KIND_PIN,
            &post,
            "version-1",
            "2026-09-12T00:00:00.000Z",
            None,
        )
        .unwrap();
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, &post),
            serde_json::to_vec(&own_pin).unwrap(),
        )
        .await
        .unwrap();
        let comment = |who: &Identity, at: &str, body: &str| {
            pin_engagement::Endorsement::sign_comment(
                &seed(who),
                &post,
                "version-1",
                at,
                None,
                body,
                Vec::new(),
                Vec::new(),
            )
            .unwrap()
        };
        let johns = comment(&john, "2026-09-12T00:00:00.500Z", "his own remark");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_COLLECTION,
            &pin_derive::comment_rkey(&post, &johns.comment_id()),
            serde_json::to_vec(&johns).unwrap(),
        )
        .await
        .unwrap();
        let alices = comment(&alice, "2026-09-12T00:00:01.000Z", "a remark");
        let like = |who: &Identity, subject: &str, at: &str| {
            pin_engagement::Endorsement::sign(
                &seed(who),
                pin_engagement::KIND_LIKE,
                subject,
                "version-1",
                at,
                None,
            )
            .unwrap()
        };

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        let knock = |value: serde_json::Value| {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        };
        let pass = |at: &'static str| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                crate::testnet::woken(ctx, &did, at.to_string())
                    .await
                    .expect("engagement pass")
            }
        };
        let page = |offset: usize, limit: usize| {
            let john = &john;
            async move {
                activity_page(
                    &john.doc,
                    &john.blobs,
                    john.author_id,
                    &john.did,
                    offset,
                    limit,
                )
                .await
                .expect("activity")
            }
        };

        knock(serde_json::to_value(like(&alice, &post, "2026-09-12T00:00:01.000Z")).unwrap());
        knock(serde_json::to_value(&alices).unwrap());
        pass("2026-09-12T00:00:02.000Z").await;
        // The comments are subjects now, so the likes on them are taken.
        knock(
            serde_json::to_value(like(&bob, &johns.comment_id(), "2026-09-12T00:00:03.000Z"))
                .unwrap(),
        );
        knock(
            serde_json::to_value(like(&bob, &alices.comment_id(), "2026-09-12T00:00:03.000Z"))
                .unwrap(),
        );
        pass("2026-09-12T00:00:04.000Z").await;
        // Held from before receipts: written straight into the log, with no receipt.
        let legacy_key =
            pin_derive::engagement_log_rkey(&post, pin_engagement::KIND_PIN, &carol.did);
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            &legacy_key,
            serde_json::to_vec(
                &pin_engagement::Endorsement::sign(
                    &seed(&carol),
                    pin_engagement::KIND_PIN,
                    &post,
                    "version-1",
                    "2026-09-11T00:00:00.000Z",
                    None,
                )
                .unwrap(),
            )
            .unwrap(),
        )
        .await
        .unwrap();

        let all = page(0, 10).await;
        let shown: Vec<(&str, &str, &str, bool)> = all
            .items
            .iter()
            .map(|i| {
                (
                    i.kind.as_str(),
                    i.actor.as_str(),
                    i.subject.as_str(),
                    i.unread,
                )
            })
            .collect();
        let johns_id = johns.comment_id();
        assert_eq!(
            shown,
            vec![
                ("like", bob.did.as_str(), johns_id.as_str(), true),
                ("comment", alice.did.as_str(), post.as_str(), true),
                ("like", alice.did.as_str(), post.as_str(), true),
                ("pin", carol.did.as_str(), post.as_str(), false),
            ],
            "newest first; his own records and bob's like of alice's comment left out",
        );
        assert_eq!((all.total, all.unread), (4, 3));
        assert_eq!(
            all.items[1].record.as_ref().and_then(|r| r.body.as_deref()),
            Some("a remark"),
            "a row has the record to draw from",
        );

        let second = page(1, 1).await;
        assert_eq!(second.items.len(), 1);
        assert_eq!(
            second.items[0], all.items[1],
            "a page is a slice of the list"
        );
        assert_eq!(
            (second.total, second.unread),
            (4, 3),
            "with totals for all of it"
        );

        // Through JSON, as the page hands back what it showed.
        crate::activity::mark_shown(
            &john.doc,
            &john.blobs,
            john.author_id,
            &serde_json::to_string(&all.items).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            page(0, 0).await.unread,
            0,
            "marking what was shown reads it"
        );

        // A receipt whose bytes have not arrived: the item reads as unread again.
        john.doc
            .set_hash(
                john.author_id,
                pin_derive::record_key(
                    pin_derive::RECEIPT_COLLECTION,
                    &pin_derive::receipt_rkey(pin_derive::ENGAGEMENT_LOG_COLLECTION, &legacy_key),
                ),
                iroh_blobs::Hash::new(b"a receipt still on its way"),
                32,
            )
            .await
            .unwrap();
        assert_eq!(page(0, 0).await.unread, 1);
    }

    /// WHAT IS DONE TO A COMMENT YOU LEFT ELSEWHERE IS TAKEN IN, LISTED, AND NOT FOLDED.
    ///
    /// John commented on a post of alice's. Carol likes that comment and replies to it, and
    /// both are knocked to john as the comment's author: he holds them, and his Activity
    /// lists them — but he folds neither, since the counts on his comment are alice's to
    /// publish under her post. A like on somebody ELSE's comment knocked at john is still
    /// not his.
    #[tokio::test]
    async fn what_is_done_to_a_comment_you_left_elsewhere_is_taken_in_and_not_folded() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = Identity::new(&world, 3).await;
        john.follows(&[]).await;
        john.has_run_before().await;
        let seed = |who: &Identity| pin_derive::did_dht_seed(&who.app_key);

        let johns = pin_engagement::Endorsement::sign_comment(
            &seed(&john),
            "alicespostsubject",
            "v1",
            "2026-10-01T00:00:01.000Z",
            None,
            "a remark on her post",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_COLLECTION,
            &pin_derive::comment_rkey("alicespostsubject", &johns.comment_id()),
            serde_json::to_vec(&johns).unwrap(),
        )
        .await
        .unwrap();

        let like = |subject: &str| {
            pin_engagement::Endorsement::sign(
                &seed(&carol),
                pin_engagement::KIND_LIKE,
                subject,
                "v1",
                "2026-10-02T00:00:00.000Z",
                None,
            )
            .unwrap()
        };
        let reply = pin_engagement::Endorsement::sign_comment(
            &seed(&carol),
            &johns.comment_id(),
            "v1",
            "2026-10-02T00:00:01.000Z",
            None,
            "agreed",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();

        let ctx = john.engagement_ctx();
        let handler = pin_rpc::HeyHandler::new(ctx.inbox.clone());
        for value in [
            serde_json::to_value(like(&johns.comment_id())).unwrap(),
            serde_json::to_value(&reply).unwrap(),
            serde_json::to_value(like("somebodyelsescomment")).unwrap(),
        ] {
            assert!(handler.accept_knock(&pin_rpc::hey_request(&value)));
        }
        let pass = crate::testnet::woken(&ctx, &john.did, "2026-10-02T00:00:02.000Z".to_string())
            .await
            .expect("engagement pass");

        assert_eq!(
            (pass.knocked, pass.knocks_not_ours),
            (1, 1),
            "the like on his comment is taken; the one on somebody else's is not his",
        );
        assert_eq!(pass.comments.taken, 1, "and so is the reply");
        assert_eq!(pass.folded, 0, "neither is folded here");

        let page = crate::activity::activity_page(
            &john.doc,
            &john.blobs,
            john.author_id,
            &john.did,
            0,
            10,
        )
        .await
        .unwrap();
        let listed: Vec<(&str, &str)> = page
            .items
            .iter()
            .map(|i| (i.kind.as_str(), i.subject.as_str()))
            .collect();
        let id = johns.comment_id();
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert!(listed.contains(&("like", id.as_str())));
        assert!(listed.contains(&("comment", id.as_str())));
        assert_eq!(page.unread, 2);
    }

    /// A COMMENT THAT NAMES YOU ELSEWHERE IS HELD, LISTED AS A MENTION, AND THE CRAWL OF
    /// ITS AUTHOR KEEPS IT.
    ///
    /// John has a post, which hosts a comment of alice's, and a comment of his own on a post
    /// of alice's. Carol names john on alice's post and under alice's comment: those are
    /// mentions. She names him on his own post and in a reply to his comment: those are
    /// comments TO him, which says more, so they stay comments. A reply under alice's comment
    /// that does not name him is held, since he hosts it, and not listed. One under a comment
    /// john has nothing to do with is not his at all.
    ///
    /// Carol is in john's graph, so her published comments are crawled — and the crawl has to
    /// admit a mention by the same rule the knock did, or it reads the comment as taken down
    /// and deletes it. Once her blob stops carrying it, it goes. Dave, whom no crawl reads,
    /// takes his back by knock.
    #[tokio::test]
    async fn a_comment_naming_you_elsewhere_is_a_mention_and_the_crawl_keeps_it() {
        use pin_engagement::{Endorsement, Facet, FacetIndex, MentionFeature, Retraction};
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let dave = Identity::new(&world, 4).await;
        john.follows_and_publishes(&[&carol.did]).await;
        let post = own_post_subject(&john);
        let seed = |who: &Identity| pin_derive::did_dht_seed(&who.app_key);
        // "@john" opens every body that names him.
        let naming_john = || {
            vec![Facet {
                index: FacetIndex {
                    byte_start: 0,
                    byte_end: 5,
                },
                features: vec![MentionFeature {
                    type_: pin_engagement::FEATURE_MENTION.into(),
                    did: john.did.clone(),
                    handle: None,
                }],
            }]
        };
        let comment = |who: &Identity, subject: &str, at: &str, body: &str, facets| {
            Endorsement::sign_comment(
                &seed(who),
                subject,
                "v1",
                at,
                None,
                body,
                Vec::new(),
                facets,
            )
            .unwrap()
        };

        let johns = comment(
            &john,
            "alicespost",
            "2026-10-01T00:00:01.000Z",
            "mine",
            vec![],
        );
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_COLLECTION,
            &pin_derive::comment_rkey("alicespost", &johns.comment_id()),
            serde_json::to_vec(&johns).unwrap(),
        )
        .await
        .unwrap();
        let alices = comment(&alice, &post, "2026-10-01T00:00:02.000Z", "on his", vec![]);

        let at = |n: u8| format!("2026-10-02T00:00:0{n}.000Z");
        let mention = comment(&carol, "alicespost", &at(1), "@john look", naming_john());
        let reply = comment(
            &carol,
            &johns.comment_id(),
            &at(2),
            "@john agreed",
            naming_john(),
        );
        let on_his = comment(&carol, &post, &at(3), "@john yours", naming_john());
        let under_alices = comment(&carol, &alices.comment_id(), &at(4), "quite", vec![]);
        let under_alices_naming = comment(
            &carol,
            &alices.comment_id(),
            &at(5),
            "@john see",
            naming_john(),
        );
        let unnamed = comment(&carol, "somebodyelsescomment", &at(6), "hello", vec![]);
        let daves = comment(&dave, "bobspost", &at(7), "@john hi", naming_john());

        let ctx = john.engagement_ctx();
        let knock = |value: serde_json::Value| {
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&value)));
        };
        let pass = |at: &'static str, crawl: bool| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                if crawl {
                    crate::engagement_once(ctx, &did, at.to_string(), true, false).await
                } else {
                    crate::testnet::woken(ctx, &did, at.to_string()).await
                }
                .expect("engagement pass")
            }
        };
        let listed = || async {
            let page = crate::activity::activity_page(
                &john.doc,
                &john.blobs,
                john.author_id,
                &john.did,
                0,
                20,
            )
            .await
            .unwrap();
            let mut listed: Vec<(String, String, String)> = page
                .items
                .iter()
                .map(|i| (i.kind.clone(), i.subject.clone(), i.actor.clone()))
                .collect();
            listed.sort();
            listed
        };
        let row = |kind: &str, subject: &str, actor: &Identity| {
            (kind.to_string(), subject.to_string(), actor.did.clone())
        };

        // Alice's first, so john hosts it and a reply under it has somewhere to land.
        knock(serde_json::to_value(&alices).unwrap());
        pass("2026-10-02T00:00:00.000Z", false).await;
        for record in [
            &mention,
            &reply,
            &on_his,
            &under_alices,
            &under_alices_naming,
            &unnamed,
            &daves,
        ] {
            knock(serde_json::to_value(record).unwrap());
        }
        let first = pass("2026-10-02T00:00:08.000Z", false).await;
        assert_eq!(
            (first.comments.taken, first.comments.not_ours),
            (6, 2),
            "all but the one under a stranger's comment; john's own on alice's post is read \
             every pass and passed over",
        );
        let mut expected = vec![
            row("comment", &post, &alice),
            row("comment", &post, &carol),
            row("comment", &johns.comment_id(), &carol),
            row("mention", "alicespost", &carol),
            row("mention", &alices.comment_id(), &carol),
            row("mention", "bobspost", &dave),
        ];
        expected.sort();
        assert_eq!(listed().await, expected);

        // Carol's comments as her blob carries them, then without the mention.
        let publish = |n: u8, records: &[&Endorsement]| {
            let comments = format!("sia://carol-comments-{n}");
            world.publish(
                &carol.did,
                &format!("sia://carol-dir-{n}"),
                serde_json::json!({
                    "profile": { "$type": "dev.sia.pin.profile", "username": "carol" },
                    "channels": [],
                    "commentsURL": comments,
                }),
            );
            world.put_blob(
                &comments,
                serde_json::to_vec(&serde_json::json!({ "comments": records })).unwrap(),
            );
        };
        let hers = [&reply, &on_his, &under_alices, &under_alices_naming];
        publish(1, &[&[&mention][..], &hers[..]].concat());
        let crawled = pass("2026-10-02T00:00:09.000Z", true).await;
        assert_eq!(crawled.comments.reached, 1, "carol's comments were read");
        assert_eq!(
            crawled.comments.withdrawn, 0,
            "a mention her blob carries is kept"
        );
        assert_eq!(listed().await, expected);

        publish(2, &hers);
        let crawled = pass("2026-10-02T00:00:10.000Z", true).await;
        assert_eq!(
            crawled.comments.withdrawn, 1,
            "and one it stopped carrying goes"
        );
        expected.retain(|r| r != &row("mention", "alicespost", &carol));
        assert_eq!(listed().await, expected);

        // Dave is read by no crawl, so his withdrawal comes by knock.
        let withdrawal = Retraction::sign_comment_withdrawal(
            &seed(&dave),
            "bobspost",
            "2026-10-02T00:00:11.000Z",
            &daves.comment_id(),
        )
        .unwrap();
        knock(serde_json::to_value(&withdrawal).unwrap());
        let last = pass("2026-10-02T00:00:12.000Z", false).await;
        assert_eq!(
            last.comments.retracted, 1,
            "a held mention is taken back by its author"
        );
        expected.retain(|r| r != &row("mention", "bobspost", &dave));
        assert_eq!(listed().await, expected);
    }

    /// AN IDENTITY THAT HAS PUBLISHED NOTHING STILL CRAWLS ITS GRAPH.
    ///
    /// It used to return before its crawl, having nothing to fold — so a reader who followed
    /// people and never posted held nobody, permanently, since hop one is this crawl's
    /// byproduct and the discovery frontier is derived from held records. Two things ended
    /// that: following a person reads their profile feed out of their record, and every
    /// identity is a subject of its own, because anyone can follow it. So there is always
    /// something to count, and the pass is the ordinary one.
    #[tokio::test]
    async fn an_identity_that_has_published_nothing_still_crawls_its_graph() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows(&[&alice.did]).await;

        let folded = engagement(&john).await;
        assert_eq!(folded.reached, 2, "himself and alice");
        assert!(john.held(&alice.did).await.is_some());

        let out = pass(&john).await;
        assert_eq!(out.resolved, 1);
        assert!(
            john.held(&carol.did).await.is_some(),
            "reached through alice"
        );
    }

    /// A NEW FOLLOW IS READ ON THE NEXT WOKEN PASS, NOT THE NEXT CRAWL.
    ///
    /// Their profile feed is what following them shows, and it is empty until their record
    /// is held — so a fold-only pass woken by this identity's own write reads anybody
    /// followed wholesale who has no record, once. A scheduled fold reads nobody, so an
    /// unreachable newcomer waits for the crawl rather than costing a resolve every pass.
    #[tokio::test]
    async fn a_new_follow_is_read_on_the_next_woken_pass() {
        // Whether or not the identity has posted: both read a newcomer through the crawl's
        // own loop body.
        for lurker in [true, false] {
            let world = World::new();
            let john = Identity::new(&world, 1).await;
            let alice = Identity::new(&world, 2).await;
            world.publish(&alice.did, "sia://alice-dir", directory("alice", &[]));
            if lurker {
                john.follows(&[&alice.did]).await;
            } else {
                john.follows_and_publishes(&[&alice.did]).await;
            }
            let fold = |newcomers| {
                let ctx = john.engagement_ctx();
                let did = john.did.clone();
                async move {
                    crate::engagement_once(
                        &ctx,
                        &did,
                        "2026-09-12T00:00:00.000Z".to_string(),
                        false,
                        newcomers,
                    )
                    .await
                    .expect("engagement pass")
                }
            };

            fold(false).await;
            assert!(
                john.held(&alice.did).await.is_none(),
                "a scheduled fold reads nobody (lurker={lurker})"
            );

            fold(true).await;
            assert!(john.held(&alice.did).await.is_some(), "lurker={lurker}");

            // Held now, so a second wake does not go and look.
            world.make_unreachable(&alice.did);
            assert_eq!(fold(true).await.unreachable, 0, "lurker={lurker}");
        }
    }

    /// A SECOND PASS OVER UNCHANGED STATE PUBLISHES NOTHING.
    ///
    /// The fold stamps `updated_at` with the time it ran, so the bytes it produces differ
    /// on every pass whether a count moved or not. Written ungated, that is an entry per
    /// subject per pass replicated to every subscriber of the channel, on an account
    /// nobody has touched — the shape the cached tally and the cached thread were each
    /// given a gate for, on the entry those two are caches OF.
    ///
    /// The cadence is what makes it worth a test rather than a note: a fold-only pass runs
    /// every 30 seconds, and its whole job is to notice a knock or this identity's own
    /// writes. When there are neither, it should cost nothing.
    #[tokio::test]
    async fn a_second_pass_over_unchanged_state_publishes_no_tally() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows_and_publishes(&[]).await;

        // John pins his own post, which is what publishing does in the app: the author is
        // pin #1 on their own bytes. One real signed record, so the fold has something to
        // fold and the crawl's `verify` has something to accept.
        let subject = own_post_subject(&john);
        let pin = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&john.app_key),
            pin_engagement::KIND_PIN,
            &subject,
            "version-1",
            "2026-09-12T00:00:00.000Z",
            None,
        )
        .expect("sign");
        // Into his OWN doc, which is where the pass reads an identity's own records from.
        // Never over the network, because the published copy lags local edits — so the
        // endorsing-directory helper above is for somebody ELSE's records, not his.
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, &subject),
            serde_json::to_vec(&pin).expect("encode"),
        )
        .await
        .expect("write endorsement");

        let first = engagement(&john).await;
        assert_eq!(first.tallies, 1, "the count has to land once");

        let second = engagement(&john).await;
        assert_eq!(
            second.tallies, 0,
            "and not again, nothing having endorsed or unendorsed it in between",
        );

        // And a count that MOVES is still published. Without this a gate that skipped
        // whenever anything was already held would pass both assertions above and then
        // silently stop publishing for good.
        let like = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&john.app_key),
            pin_engagement::KIND_LIKE,
            &subject,
            "version-1",
            "2026-09-12T00:00:02.000Z",
            None,
        )
        .expect("sign");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_LIKE, &subject),
            serde_json::to_vec(&like).expect("encode"),
        )
        .await
        .expect("write endorsement");

        assert_eq!(
            engagement(&john).await.tallies,
            1,
            "a new gesture is a new count, and it has to reach the channel",
        );
    }

    /// The conversation beside it, which is the same gate on the entry next door.
    ///
    /// Worth its own scenario rather than trusting the tally's: the two are gated on
    /// different predicates, because a tally has folded its set down to a number and needs
    /// a `setRoot` to compare, where a conversation still carries the signed records and
    /// comparing them IS the set comparison.
    #[tokio::test]
    async fn a_second_pass_over_unchanged_state_republishes_no_conversation() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        john.follows_and_publishes(&[]).await;

        // Alice comments on john's post and john holds it — the state after a knock was
        // taken, which is what the fold turns into a published conversation.
        //
        // John's own pin goes in beside it, and not as scenery: it is the post an idle
        // account carries, and these passes crawl — so each one folds every subject the
        // log holds a record for, the comment's included, and the gate is all that stops
        // a rewrite.
        let subject = own_post_subject(&john);
        let pin = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&john.app_key),
            pin_engagement::KIND_PIN,
            &subject,
            "version-1",
            "2026-09-12T00:00:00.000Z",
            None,
        )
        .expect("sign");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(pin_engagement::KIND_PIN, &subject),
            serde_json::to_vec(&pin).expect("encode"),
        )
        .await
        .expect("write endorsement");
        let comment = pin_engagement::Endorsement::sign_comment(
            &pin_derive::did_dht_seed(&alice.app_key),
            &subject,
            "version-1",
            "2026-09-12T00:00:01.000Z",
            None,
            "a remark",
            Vec::new(),
            Vec::new(),
        )
        .expect("sign comment");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_LOG_COLLECTION,
            &pin_derive::comment_log_rkey(&subject, &comment.comment_id(), &alice.did),
            serde_json::to_vec(&comment).expect("encode"),
        )
        .await
        .expect("hold comment");

        let first = engagement(&john).await;
        assert_eq!(first.comments.published, 1, "the conversation has to land");

        let second = engagement(&john).await;
        assert_eq!(
            second.comments.published, 0,
            "and not again, nobody having commented or withdrawn in between",
        );
    }

    /// The same scenario with alice's edge removed: carol stays invisible.
    ///
    /// The negative half, and the one that makes the positive mean something — without it
    /// a pass that read everybody would pass the test above.
    #[tokio::test]
    async fn a_stranger_nobody_points_at_stays_invisible() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(&alice.did, "sia://alice-dir", directory("alice", &[]));
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        john.follows(&[&alice.did]).await;

        john.hop_one(&alice.did).await;

        let out = pass(&john).await;
        assert_eq!(out.resolved, 0, "nothing points at carol");
        assert!(
            john.held(&carol.did).await.is_none(),
            "carol is published and still not visible: reachability is the edge, not the network",
        );
    }

    /// Somebody the network cannot answer for is NOT somebody who published nothing.
    ///
    /// The shape that has bitten this repo three times — the orphan sweep, the settings
    /// wipe, the identity publisher — is an inability to read becoming a written claim.
    /// Here it would mean recording carol as an identity with no name and no edges, which
    /// takes her branch of the graph with it: nothing she follows reaches the frontier.
    #[tokio::test]
    async fn an_unreachable_stranger_is_not_recorded_as_empty() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        world.make_unreachable(&carol.did);
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        let out = pass(&john).await;

        assert_eq!(out.unreachable, 1, "the pass reports it could not read her");
        assert_eq!(out.resolved, 0);
        assert!(
            john.held(&carol.did).await.is_none(),
            "no record: silence is not an answer about what she publishes",
        );
    }

    /// A pointer that outlives its object reads the same way — a failed read, not an
    /// empty identity. Ordinary during the grace window after a republish.
    #[tokio::test]
    async fn a_pointer_with_no_object_behind_it_records_nothing() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-dir", directory("carol", &[]));
        // Her packet still resolves and names a blob that is gone.
        world.drop_blob("sia://carol-dir");
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        let out = pass(&john).await;

        assert_eq!(out.unreachable, 1);
        assert!(john.held(&carol.did).await.is_none());
    }

    /// The crawl never reads YOU.
    ///
    /// Anyone in your graph who follows one of your channels names your own did as an
    /// edge, so without the exclusion a pass spends a resolve and a download to be told,
    /// staler, what local state already holds. Found once by simulation against an oracle;
    /// this is the same claim asserted directly against a pass.
    #[tokio::test]
    async fn the_crawl_never_reads_its_own_identity() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;

        // Alice follows john back, so john's own did is an edge on a record he holds.
        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&john.did]),
        );
        world.publish(&john.did, "sia://john-dir", directory("john", &[]));
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        let out = pass(&john).await;

        assert_eq!(
            out.resolved, 0,
            "john is on a held record's edge and is skipped"
        );
        assert!(john.held(&john.did).await.is_none());
    }

    /// A standing member of one of this identity's members-only channels, never read, is
    /// read by a discovery pass — so `get` can recognize their devices by their reach.
    #[tokio::test]
    async fn a_pass_reads_an_unread_member_of_an_own_channel() {
        let world = World::new();
        let owner = Identity::new(&world, 1).await;
        let k = [61u8; 32];
        let channel_id = pin_crypto::channel_id(&k);
        owner
            .set_settings(serde_json::json!({
                "myChannels": [{
                    "channelID": channel_id,
                    "channelKey": pin_crypto::channel_key_to_base64(&k),
                    "name": "Secret",
                    "visibility": "secret",
                }],
            }))
            .await;
        let member = "did:dht:member";
        world.publish(member, "sia://member-dir", directory("member", &[]));
        crate::write_record(
            &owner.doc,
            owner.author_id,
            pin_derive::MEMBERS_COLLECTION,
            &pin_derive::member_rkey(&channel_id, "seat-1"),
            serde_json::to_vec(&serde_json::json!({
                "id": "seat-1",
                "did": member,
                "encKey": "ZW5j",
                "leaf": 1,
                "addedAt": "2026-10-01T00:00:00.000Z",
            }))
            .unwrap(),
        )
        .await
        .unwrap();

        let ctx = owner.discover_ctx();
        crate::discover_once(&ctx, &owner.did).await.expect("pass");
        crate::queue::drain_ready(&ctx, &owner.did, "2026-10-19T00:00:00.000Z").await;

        assert!(owner.held(member).await.is_some(), "the member was read");
    }

    /// A visit reads a person now and records them, and tells a directory that is not
    /// there from one nobody could be asked for — recording only what it read.
    #[tokio::test]
    async fn a_visit_reads_and_records_and_tells_absent_from_unreachable() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = me.discover_ctx();
        let at = "2026-10-21T00:00:00.000Z";

        world.publish("did:dht:there", "sia://there-dir", directory("there", &[]));
        let visit = crate::visit_person(&ctx, &me.did, "did:dht:there", at).await;
        let crate::Visit::Read { record, .. } = visit else {
            panic!("read: {visit:?}");
        };
        assert_eq!(record.profile.unwrap()["username"], "there");
        assert!(me.held("did:dht:there").await.is_some(), "and recorded");

        // Nobody published under this key, and the network said so.
        assert_eq!(
            crate::visit_person(&ctx, &me.did, "did:dht:empty", at).await,
            crate::Visit::Absent
        );

        world.publish(
            "did:dht:asleep",
            "sia://asleep-dir",
            directory("asleep", &[]),
        );
        world.make_unreachable("did:dht:asleep");
        assert!(matches!(
            crate::visit_person(&ctx, &me.did, "did:dht:asleep", at).await,
            crate::Visit::Unreachable { .. }
        ));
        assert!(me.held("did:dht:empty").await.is_none());
        assert!(me.held("did:dht:asleep").await.is_none());

        // Published, so only the guard stands between this identity and its own record.
        world.publish(&me.did, "sia://me-dir", directory("me", &[]));
        assert!(matches!(
            crate::visit_person(&ctx, &me.did, &me.did, at).await,
            crate::Visit::Unreachable { .. }
        ));
        assert!(me.held(&me.did).await.is_none(), "never recorded");
    }

    /// A LOOK-UP FALLS TO WHAT IS HELD WHEN THEIR PACKET IS GONE: an identity offline past its
    /// packet's expiry, or one nobody can reach, answers with the record held for them,
    /// marked held; one read now is fresh. Only a visit counts as looking at them.
    #[tokio::test]
    async fn a_look_up_falls_to_the_held_record_when_their_packet_is_gone() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = me.discover_ctx();
        let at = "2026-11-10T00:00:00.000Z";
        let them = "did:dht:asleep";
        let fresh = crate::ladder::Freshness::Fresh;
        let held = crate::ladder::Freshness::Held;

        world.publish(them, "sia://asleep-dir", directory("asleep", &[]));
        let crate::Visit::Read { freshness, .. } =
            crate::look_up_person(&ctx, &me.did, them, at).await
        else {
            panic!("read");
        };
        assert_eq!(freshness, fresh);
        assert!(
            crate::sightings::person_sighting(&me.doc, &me.blobs, me.author_id, them)
                .await
                .is_none(),
            "a look-up is not a look"
        );

        // Their packet aged off the DHT: absent, and the held record answers.
        world.put_packet(them, Vec::new());
        let visit = crate::look_up_person(&ctx, &me.did, them, at).await;
        let crate::Visit::Read { record, freshness } = visit else {
            panic!("held: {visit:?}");
        };
        assert_eq!(freshness, held);
        assert_eq!(record.profile.unwrap()["username"], "asleep");

        // Nobody answers: the same.
        world.make_unreachable(them);
        assert!(matches!(
            crate::look_up_person(&ctx, &me.did, them, at).await,
            crate::Visit::Read { freshness: f, .. } if f == held
        ));

        // A visit answers the same, and counts as looking at them.
        assert!(matches!(
            crate::visit_person(&ctx, &me.did, them, at).await,
            crate::Visit::Read { freshness: f, .. } if f == held
        ));
        assert!(
            crate::sightings::person_sighting(&me.doc, &me.blobs, me.author_id, them)
                .await
                .is_some()
        );

        // Nothing held: the miss as it was.
        world.make_unreachable("did:dht:never");
        assert!(matches!(
            crate::look_up_person(&ctx, &me.did, "did:dht:never", at).await,
            crate::Visit::Unreachable { .. }
        ));
    }

    /// Somebody seated in an own channel is read as they are seated, beside the discovery
    /// loop and not by a pass of it.
    #[tokio::test]
    async fn a_member_is_read_as_they_are_seated() {
        let world = World::new();
        let owner = Identity::new(&world, 1).await;
        let k = [62u8; 32];
        let channel_id = pin_crypto::channel_id(&k);
        owner
            .set_settings(serde_json::json!({
                "myChannels": [{
                    "channelID": channel_id,
                    "channelKey": pin_crypto::channel_key_to_base64(&k),
                    "name": "Secret",
                    "visibility": "secret",
                }],
            }))
            .await;
        let member = "did:dht:seated";
        world.publish(member, "sia://seated-dir", directory("seated", &[]));
        let asks = crate::Asks::default();
        let ctx = crate::DiscoverContext {
            asks: asks.clone(),
            ..owner.discover_ctx()
        };
        let passes = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let counter = passes.clone();
        let spinning = crate::run_discover_loop(
            ctx,
            owner.did.clone(),
            std::time::Duration::from_secs(600),
            || "2026-10-19T00:00:00.000Z".to_string(),
            move |_| *counter.lock().unwrap() += 1,
        );
        let drive = async {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            while *passes.lock().unwrap() < 1 {
                assert!(tokio::time::Instant::now() < deadline, "the first pass ran");
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert!(owner.held(member).await.is_none(), "nobody seated yet");

            crate::members::invite(
                &owner.doc,
                &owner.blobs,
                owner.author_id,
                &owner.app_key,
                &k,
                member,
                &[7u8; 32],
                "2026-10-19T00:00:00.000Z",
                &asks,
            )
            .await
            .expect("seat");
            while owner.held(member).await.is_none() {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "the member was read"
                );
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert_eq!(*passes.lock().unwrap(), 1, "by the reader, not a pass");
        };
        tokio::select! {
            _ = spinning => unreachable!("the loop never returns"),
            () = drive => {}
        }
    }

    /// A resolve that succeeds with an OLD packet must not become a permanent answer.
    ///
    /// The nastiest thing a real network does, and the one the other four scenarios cannot
    /// reach: not silence, but a confident wrong answer. Carol has followed dave and
    /// republished; the store john reads still serves her previous packet. Dave is
    /// genuinely reachable through her and john cannot see him yet — which is correct, and
    /// the point is that it is TEMPORARY. Once the store catches up, the crawl's own
    /// refresh has to notice and pick him up, with nobody re-asking.
    #[tokio::test]
    async fn a_stale_read_is_corrected_rather_than_kept() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let dave = Identity::new(&world, 4).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did]),
        );
        world.publish(&carol.did, "sia://carol-v1", directory("carol", &[]));
        world.publish(&dave.did, "sia://dave-dir", directory("dave", &[]));
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        // John reads carol as she currently reads: following nobody.
        let first = pass(&john).await;
        assert_eq!(first.resolved, 1);
        assert!(john
            .held(&carol.did)
            .await
            .expect("carol")
            .handle_follows
            .is_empty());

        // Carol follows dave and republishes. The store john reads has not caught up, and
        // still answers — with her old packet, naming her old blob.
        world.republish_lagging(
            &carol.did,
            "sia://carol-v2",
            directory("carol", &[&dave.did]),
        );

        let stale = pass(&john).await;
        assert_eq!(stale.resolved, 0, "dave is not on the frontier yet");
        assert!(
            john.held(&dave.did).await.is_none(),
            "john cannot see through an edge the store has not served him",
        );

        // The store catches up. Nobody asks for anything; the rotation comes round.
        world.propagate(&carol.did);
        let caught_up = pass(&john).await;
        assert!(
            caught_up.refreshed >= 1,
            "the pointer moved, so the refresh downloads rather than confirming",
        );
        assert_eq!(
            john.held(&carol.did).await.expect("carol").handle_follows,
            vec![dave.did.clone()],
            "her new edge is held",
        );

        // And the ring beyond opens up in the SAME pass. The frontier this pass started
        // from could not contain dave — carol's edge to him did not exist in anything john
        // held when it was computed — so the re-read that revealed him recomputes it. Every
        // widening of the graph arrives by this route, and before the recompute each one
        // waited out another full cadence.
        assert_eq!(caught_up.revealed, 1, "dave is who the re-read turned up");
        assert_eq!(caught_up.resolved, 1);
        assert!(john.held(&dave.did).await.is_some(), "dave becomes visible");

        // And the pass after it has nothing left to do, rather than the read arriving there.
        let onward = pass(&john).await;
        assert_eq!(onward.resolved, 0);
        assert_eq!(onward.revealed, 0);
    }

    /// An edge that points somewhere already held reveals nobody.
    ///
    /// The other half of the recompute, and the one that says it is a widening check rather
    /// than a change check: carol follows dave, who john already holds. Her record moves,
    /// so the re-read downloads — and there is nobody new behind it. The graph got denser
    /// without getting bigger.
    ///
    /// What this does NOT prove is that the re-rank was SKIPPED. That guard is a cost guard
    /// and costs nothing observable from out here; the assertion is that the pass reads
    /// nobody it had no reason to.
    #[tokio::test]
    async fn an_edge_onto_somebody_held_reveals_nobody() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let alice = Identity::new(&world, 2).await;
        let carol = Identity::new(&world, 3).await;
        let dave = Identity::new(&world, 4).await;

        world.publish(
            &alice.did,
            "sia://alice-dir",
            directory("alice", &[&carol.did, &dave.did]),
        );
        world.publish(&carol.did, "sia://carol-v1", directory("carol", &[]));
        world.publish(&dave.did, "sia://dave-dir", directory("dave", &[]));
        john.follows(&[&alice.did]).await;
        john.hop_one(&alice.did).await;

        // Both of alice's follows are read, so the whole graph is held.
        let first = pass(&john).await;
        assert_eq!(first.resolved, 2);
        assert!(john.held(&dave.did).await.is_some(), "dave is held already");

        // Carol now follows dave too. Her pointer moves, so the rotation downloads her.
        world.publish(
            &carol.did,
            "sia://carol-v2",
            directory("carol", &[&dave.did]),
        );
        let denser = pass(&john).await;
        assert!(denser.refreshed >= 1, "her record moved, so it was re-read");
        assert_eq!(
            john.held(&carol.did).await.expect("carol").handle_follows,
            vec![dave.did.clone()],
            "the new edge is held",
        );
        assert_eq!(denser.revealed, 0, "dave was never news");
        assert_eq!(denser.resolved, 0, "so nothing was read for him again");
    }
}

/// WHAT A PASS PAYS TO READ ITS OWN LOG — measured, because the shape is not obvious from
/// the call site and the recorded guess about it was wrong.
///
/// `log_records_for` is called ONCE PER TOUCHED SUBJECT, and each call opens with
/// `list_rkeys`, which is `Query::all()` over the whole doc with the prefix stripped in
/// Rust. So the scan is not paid once a pass — it is paid once per subject, and again by
/// `held_for` on the comments lane beside it. Two whole-doc scans per touched subject.
///
/// That is a different cost from the fold's arithmetic, which `pin-engagement`'s own cost
/// module measures at well under two seconds for a million records. This is the half that
/// grows with what the doc HOLDS rather than with what the pass folds, and it is the one
/// worth knowing a number for before anything is redesigned around it.
#[cfg(test)]
mod cost {
    use super::*;
    use std::time::Instant;

    const SIZES: &[usize] = &[200, 1_000];
    const BIG_SIZES: &[usize] = &[10_000, 50_000];

    /// A subject every seeded record folds into, so a gather has to read all of them — the
    /// viral shape, and the expensive one.
    const HOT: &str = "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a";

    /// Fill the engagement log with `n` records on one subject, written the way the pass
    /// writes them so the keys a scan strips are the real ones.
    async fn seed_log(who: &Identity, n: usize) {
        for i in 0..n {
            let actor = format!("did:dht:{i:0>52}");
            let rkey = pin_derive::engagement_log_rkey(HOT, "like", &actor);
            let record = serde_json::json!({
                "kind": "like",
                "actor": actor,
                "subject": HOT,
                "version": "bafkreiaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "createdAt": "2026-08-11T12:00:00.000Z",
                "sig": pin_crypto::b64_encode(&[7u8; 64]),
            });
            crate::write_record(
                &who.doc,
                who.author_id,
                pin_derive::ENGAGEMENT_LOG_COLLECTION,
                &rkey,
                serde_json::to_vec(&record).expect("encode"),
            )
            .await
            .expect("seed");
        }
    }

    async fn measure(n: usize) {
        let world = World::new();
        let who = Identity::new(&world, 1).await;
        seed_log(&who, n).await;
        let ctx = who.engagement_ctx();

        let t0 = Instant::now();
        let rkeys = crate::list_rkeys(
            &who.doc,
            who.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
        )
        .await
        .expect("scan");
        let scan = t0.elapsed();

        // The scan is handed in, as the pass hands it in — so what is timed here is the
        // gather alone, which is what the hoist left behind.
        let t1 = Instant::now();
        let records = crate::engagement::log_records_for(&ctx, &rkeys, HOT).await;
        let gather = t1.elapsed();

        // The gate that says this measured something rather than scanning an empty doc or
        // gathering nothing. Without it a broken seed reports an encouragingly small
        // number for the wrong reason.
        assert_eq!(rkeys.len(), n, "the scan sees every seeded record");
        assert_eq!(records.len(), n, "and the gather reads every one of them");

        println!(
            "  n={n:>7}  scan={:>9.1?}  gather={:>9.1?}  (a pass pays 2 gathers per touched subject)",
            scan, gather,
        );
    }

    fn header() {
        println!(
            "\nengagement-log read cost, n records on one subject — {}",
            if cfg!(debug_assertions) {
                "DEBUG BUILD: read the shape, not the absolute numbers"
            } else {
                "RELEASE BUILD"
            },
        );
    }

    #[tokio::test]
    async fn the_log_read_is_measured() {
        header();
        for &n in SIZES {
            measure(n).await;
        }
    }

    /// `cargo test -p pin-curator --release -- --ignored --nocapture cost::`
    #[tokio::test]
    #[ignore = "slow to seed; run deliberately with --release --nocapture"]
    async fn the_log_read_at_scale() {
        header();
        for &n in BIG_SIZES {
            measure(n).await;
        }
    }
}

/// Where a held channel's content key comes from, against a real doc.
#[cfg(test)]
mod content_keys {
    use super::*;

    async fn settings_of(who: &Identity) -> crate::SettingsView {
        crate::read_settings(&who.doc, &who.blobs, who.author_id, &who.app_key)
            .await
            .expect("settings")
    }

    async fn held(
        who: &Identity,
        channel_id: &str,
        k: &[u8; 32],
        author: &str,
    ) -> Option<pin_channel::ContentKey> {
        let settings = settings_of(who).await;
        crate::held_content_key(
            &who.doc,
            &who.blobs,
            who.author_id,
            &who.app_key,
            &settings,
            channel_id,
            k,
            author,
        )
        .await
    }

    #[tokio::test]
    async fn an_owned_channel_s_content_key_is_derived() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows_and_publishes(&[]).await;
        let k = john.channel_key();
        let channel_id = pin_crypto::channel_id(&k);

        assert_eq!(
            held(&john, &channel_id, &k, "unused for an owned channel").await,
            Some(pin_channel::author_sealing(&john.app_key, &k).content)
        );
    }

    /// John owns one channel, recorded with this visibility.
    async fn owning(john: &Identity, visibility: &str) -> ([u8; 32], String) {
        let k = john.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        john.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "visibility": visibility,
            }],
        }))
        .await;
        (k, channel_id)
    }

    #[tokio::test]
    async fn a_private_channel_seals_its_posts_for_members_alone() {
        // Private shows its page to anyone and its posts to members, so its objects carry no
        // read key — the same as secret. What differs, the profile in the head, is decided
        // by the manifest at the seal.
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (k, _) = owning(&john, "private").await;
        let settings = settings_of(&john).await;
        let sealing = crate::channel_sealing(
            &john.doc,
            &john.blobs,
            john.author_id,
            &john.app_key,
            &settings,
            &k,
        )
        .await
        .unwrap();
        assert!(!sealing.publish_read_key);
        assert_eq!(sealing.content.epoch, 0);
    }

    async fn sealing_of(john: &Identity, k: &[u8; 32]) -> Result<pin_channel::ContentKey, String> {
        let settings = settings_of(john).await;
        crate::channel_sealing(
            &john.doc,
            &john.blobs,
            john.author_id,
            &john.app_key,
            &settings,
            k,
        )
        .await
        .map(|s| {
            assert_eq!(
                s.publish_read_key,
                !crate::members_only(&settings, &pin_crypto::channel_id(k))
            );
            s.content
        })
    }

    #[tokio::test]
    async fn a_secret_channel_seals_at_its_member_tree_s_epoch_with_no_read_key() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (k, channel_id) = owning(&john, "secret").await;
        let invite = |did: &'static str| {
            let john = &john;
            async move {
                crate::members::invite(
                    &john.doc,
                    &john.blobs,
                    john.author_id,
                    &john.app_key,
                    &k,
                    did,
                    &pin_crypto::enc_public(&[2u8; 32]),
                    "2026-10-01T00:00:00Z",
                    &Default::default(),
                )
                .await
                .unwrap();
            }
        };
        assert_eq!(sealing_of(&john, &k).await.unwrap().epoch, 0);
        invite("did:dht:bob").await;
        invite("did:dht:carol").await;
        crate::members::remove(
            &john.doc,
            &john.blobs,
            john.author_id,
            &channel_id,
            "did:dht:bob",
            "2026-10-02T00:00:00Z",
            &Default::default(),
        )
        .await
        .unwrap();
        let content = sealing_of(&john, &k).await.unwrap();
        assert_eq!(content.epoch, 1);
        assert_eq!(
            content.key,
            pin_derive::channel_content_key(&john.app_key, &channel_id, 1)
        );
        // What every reader of an owned channel's key is handed is the same.
        assert_eq!(held(&john, &channel_id, &k, "unused").await, Some(content));
    }

    #[tokio::test]
    async fn a_public_channel_seals_the_public_way_whatever_its_roster() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (k, _) = owning(&john, "public").await;
        assert_eq!(
            sealing_of(&john, &k).await.unwrap(),
            pin_channel::author_sealing(&john.app_key, &k).content
        );
    }

    #[tokio::test]
    async fn a_secret_channel_whose_roster_will_not_read_is_not_sealed_at_all() {
        // Never a fallback: the public way would hand its content to anyone holding K.
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (k, channel_id) = owning(&john, "secret").await;
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::MEMBERS_COLLECTION,
            &pin_derive::member_rkey(&channel_id, "broken"),
            b"not json".to_vec(),
        )
        .await
        .unwrap();
        assert!(sealing_of(&john, &k).await.is_err());
        assert_eq!(held(&john, &channel_id, &k, "unused").await, None);
    }

    #[test]
    fn a_manifest_says_whether_only_members_may_read_it() {
        assert!(crate::manifest_is_members_only(
            r#"{"visibility":"secret","items":[]}"#
        ));
        assert!(crate::manifest_is_members_only(
            r#"{"visibility":"private","items":[]}"#
        ));
        assert!(!crate::manifest_is_members_only(
            r#"{"visibility":"public"}"#
        ));
        assert!(!crate::manifest_is_members_only(
            r#"{"visibility":"obscure"}"#
        ));
        assert!(!crate::manifest_is_members_only(r#"{"items":[]}"#));
        assert!(!crate::manifest_is_members_only("not json"));
    }

    #[tokio::test]
    async fn a_secret_manifest_is_sealed_at_the_roster_s_epoch_and_never_without_one() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let k = john.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        for did in ["did:dht:bob", "did:dht:carol"] {
            crate::members::invite(
                &john.doc,
                &john.blobs,
                john.author_id,
                &john.app_key,
                &k,
                did,
                &pin_crypto::enc_public(&[2u8; 32]),
                "2026-10-01T00:00:00Z",
                &Default::default(),
            )
            .await
            .unwrap();
        }
        crate::members::remove(
            &john.doc,
            &john.blobs,
            john.author_id,
            &channel_id,
            "did:dht:bob",
            "2026-10-02T00:00:00Z",
            &Default::default(),
        )
        .await
        .unwrap();
        let secret = r#"{"visibility":"secret","items":[]}"#;
        let doc = Some((&john.doc, &john.blobs, john.author_id));

        let sealing = crate::manifest_sealing(doc, &john.app_key, &k, secret)
            .await
            .unwrap();
        assert!(!sealing.publish_read_key);
        assert_eq!(sealing.content.epoch, 1);

        // No doc to read the roster from: refused, never sealed the public way.
        assert!(crate::manifest_sealing(None, &john.app_key, &k, secret)
            .await
            .is_err());

        // A public manifest needs no doc at all.
        let public = crate::manifest_sealing(None, &john.app_key, &k, r#"{"visibility":"public"}"#)
            .await
            .unwrap();
        assert!(public.publish_read_key);
        assert_eq!(
            public.content,
            pin_channel::author_sealing(&john.app_key, &k).content
        );
    }

    #[tokio::test]
    async fn an_own_doc_value_from_before_a_rotation_still_reads() {
        // Read with the current key alone, a floor republished after a removal would drop
        // every tally written before it.
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let k = john.channel_key();
        for epoch in [0u32, 3] {
            let sealing = crate::doc_sealing(pin_channel::author_sealing_at(
                &john.app_key,
                &k,
                epoch,
                true,
            ));
            let bytes =
                crate::seal_doc_value(&sealing, &serde_json::json!({ "n": epoch })).unwrap();
            let read: Option<serde_json::Value> =
                crate::open_own_doc_value(&john.app_key, &k, &bytes);
            assert_eq!(read, Some(serde_json::json!({ "n": epoch })));
        }
    }

    #[tokio::test]
    async fn a_subscribed_channel_s_content_key_comes_from_the_cached_head() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let theirs = [5u8; 32];
        let channel_id = pin_crypto::channel_id(&theirs);
        john.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&theirs),
            }],
        }))
        .await;

        // Subscribed with nothing cached yet: not known, and never a guess.
        assert_eq!(
            held(&john, &channel_id, &theirs, &crate::own_did(&[9u8; 32])).await,
            None
        );

        // Sealed by somebody else's AppKey, so a derivation from John's could not match.
        let their_sealing = pin_channel::author_sealing(&[9u8; 32], &theirs);
        let blob =
            pin_channel::seal(&their_sealing, pin_channel::Kind::Manifest, b"{}").expect("seal");
        crate::write_record(
            &john.doc,
            john.author_id,
            crate::SUB_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .expect("cache");
        assert_eq!(
            held(&john, &channel_id, &theirs, &crate::own_did(&[9u8; 32])).await,
            Some(their_sealing.content)
        );
        // The same head, checked against anybody but the one who signed it, hands out no
        // key: anyone holding K can make a head, and a forged one would hand its reader a
        // key of the forger's choosing.
        assert_eq!(
            held(&john, &channel_id, &theirs, &crate::own_did(&[8u8; 32])).await,
            None
        );
    }

    #[tokio::test]
    async fn a_cached_head_with_no_read_key_yields_none() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let theirs = [5u8; 32];
        let channel_id = pin_crypto::channel_id(&theirs);
        john.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&theirs),
            }],
        }))
        .await;
        let members_only = pin_channel::Sealing {
            publish_read_key: false,
            ..pin_channel::author_sealing(&[9u8; 32], &theirs)
        };
        crate::write_record(
            &john.doc,
            john.author_id,
            crate::SUB_COLLECTION,
            &channel_id,
            pin_channel::seal(&members_only, pin_channel::Kind::Manifest, b"{}")
                .expect("seal")
                .into_bytes(),
        )
        .await
        .expect("cache");
        assert_eq!(
            held(&john, &channel_id, &theirs, &crate::own_did(&[9u8; 32])).await,
            None
        );
    }
}

/// A screen's read of one channel (`crate::read_channel`), on the branches that answer from
/// what is held. The network branch reads through the pull loop's own step, which needs a
/// connected Sia session, and is reached by no Rust test.
#[cfg(test)]
mod channel_reads {
    use super::*;

    const NOW: &str = "2026-12-01T00:00:00.000Z";

    fn pull_ctx(me: &Identity) -> crate::PullContext {
        crate::PullContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: me.app_key,
            asks: Default::default(),
            readers: None,
        }
    }

    /// The manifest JSON a channel's author wrote, with its fields deliberately out of the
    /// order a serializer would put them in.
    const AUTHORED: &str = r#"{"version":1,"publishedAt":"2026-11-30T00:00:00.000Z","name":"Theirs","items":[],"description":"z first, a after"}"#;

    /// A CHANNEL THIS IDENTITY READS ANSWERS FROM THE PULL LOOP'S CACHE, as its author wrote
    /// it, without reading the network.
    #[tokio::test]
    async fn a_read_channel_answers_from_the_cache_as_its_author_wrote_it() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let theirs = [5u8; 32];
        let their_app_key = [9u8; 32];
        let channel_id = pin_crypto::channel_id(&theirs);
        me.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&theirs),
                "didDht": crate::own_did(&their_app_key),
            }],
        }))
        .await;
        let blob = pin_channel::seal(
            &pin_channel::author_sealing(&their_app_key, &theirs),
            pin_channel::Kind::Manifest,
            AUTHORED.as_bytes(),
        )
        .expect("seal");
        crate::write_record(
            &me.doc,
            me.author_id,
            crate::SUB_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .expect("cache");

        assert_eq!(
            crate::read_channel(&pull_ctx(&me), &channel_id, false, NOW).await,
            Ok(AUTHORED.to_string())
        );
        // Answered without reading: a read leaves the pull loop's mark behind, whatever it
        // finds, and a read that failed would answer this same copy.
        assert_eq!(
            crate::read_record(
                &me.doc,
                &me.blobs,
                me.author_id,
                pin_derive::PULL_COLLECTION,
                &channel_id,
            )
            .await
            .expect("read"),
            None
        );
    }

    /// AN OWNED CHANNEL ANSWERS FROM ITS OWN RECORD, which every commit writes.
    #[tokio::test]
    async fn an_owned_channel_answers_from_its_own_record() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let k = me.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        me.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "name": "Mine",
                "visibility": "public",
            }],
        }))
        .await;
        let blob = pin_channel::seal(
            &pin_channel::author_sealing(&me.app_key, &k),
            pin_channel::Kind::Manifest,
            AUTHORED.as_bytes(),
        )
        .expect("seal");
        crate::write_record(
            &me.doc,
            me.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .expect("record");

        // Fresh as well: an owned channel's record is never behind its own publish.
        for fresh in [false, true] {
            assert_eq!(
                crate::read_channel(&pull_ctx(&me), &channel_id, fresh, NOW).await,
                Ok(AUTHORED.to_string())
            );
        }
    }

    /// A CHANNEL THIS IDENTITY NEITHER OWNS NOR READS IS NOT FOUND, and before the doc is
    /// restored nothing is known about which channels are its own.
    #[tokio::test]
    async fn a_channel_not_owned_or_read_is_not_found_and_unrestored_is_not_loaded() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        assert_eq!(
            crate::read_channel(&pull_ctx(&me), "abc", false, NOW).await,
            Err(crate::ChannelReadError::NotLoaded)
        );
        me.set_settings(serde_json::json!({})).await;
        assert_eq!(
            crate::read_channel(&pull_ctx(&me), "abc", false, NOW).await,
            Err(crate::ChannelReadError::NotFound)
        );
    }

    /// THE API ANSWERS THE MANIFEST AS A STRING, and names the channel by `channelID`.
    #[tokio::test]
    async fn the_channel_read_answers_the_manifest_as_a_string() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let k = me.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        me.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "name": "Mine",
                "visibility": "public",
            }],
        }))
        .await;
        let blob = pin_channel::seal(
            &pin_channel::author_sealing(&me.app_key, &k),
            pin_channel::Kind::Manifest,
            AUTHORED.as_bytes(),
        )
        .expect("seal");
        crate::write_record(
            &me.doc,
            me.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .expect("record");
        let gestures = crate::GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: Default::default(),
        };
        let net = crate::api::ReadNetwork {
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            readers: None,
        };
        let request = serde_json::json!({ "read": "channel", "channelID": channel_id });
        let answer: serde_json::Value = serde_json::from_str(
            &crate::api::read_with(&gestures, Some(&net), &request.to_string(), NOW).await,
        )
        .unwrap();
        assert_eq!(answer, serde_json::json!({ "ok": AUTHORED }));

        let elsewhere: serde_json::Value = serde_json::from_str(
            &crate::api::read_with(
                &gestures,
                Some(&net),
                r#"{"read":"channel","channelID":"abc","fresh":true}"#,
                NOW,
            )
            .await,
        )
        .unwrap();
        assert_eq!(elsewhere["error"]["kind"], "not-found");
    }

    /// THE SLAB INSPECTOR KNOWS AN OBJECT BY WHAT THIS IDENTITY MADE OF IT: an owned post,
    /// its file, its channel's picture, what it pins.
    #[tokio::test]
    async fn the_slabs_read_labels_owned_posts_files_images_and_pins() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let k = me.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        me.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "name": "Mine",
                "visibility": "public",
            }],
        }))
        .await;
        let manifest = serde_json::json!({
            "version": 1,
            "publishedAt": "2026-12-01T00:00:00.000Z",
            "name": "Mine",
            "description": "",
            "authorPubkey": "",
            "avatar": { "itemURL": "https://idx/objects/av1/shared", "mimeType": "image/png" },
            "items": [
                {
                    "id": "post1", "itemURL": "sia://post1", "type": "text", "title": "Hello",
                    "publishedAt": "2026-12-01T00:00:00.000Z", "mimeType": "text/markdown",
                    "byteSize": 5,
                    "attachments": [{
                        "url": "sia://photo", "mimeType": "image/png", "byteSize": 64,
                        "filename": "a.png", "objectID": "photo",
                    }],
                },
                {
                    "id": "post2", "itemURL": "sia://post2", "type": "text", "title": "",
                    "summary": "words go here", "publishedAt": "2026-12-01T00:00:01.000Z",
                    "mimeType": "text/markdown", "byteSize": 13,
                },
            ],
        });
        let blob = pin_channel::seal(
            &pin_channel::author_sealing(&me.app_key, &k),
            pin_channel::Kind::Manifest,
            manifest.to_string().as_bytes(),
        )
        .expect("seal");
        crate::write_record(
            &me.doc,
            me.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .expect("record");
        let pin = crate::pins::PinnedRecord {
            item: serde_json::from_value(serde_json::json!({
                "id": "lib1", "itemURL": "sia://lib1", "type": "file", "title": "Notes",
                "publishedAt": "2026-12-01T00:00:00.000Z", "mimeType": "text/plain",
                "byteSize": 3,
            }))
            .expect("item"),
            channel: crate::pins::PinnedChannel {
                author_handle: String::new(),
                channel_id: crate::pins::LIBRARY_CHANNEL_ID.into(),
                name: crate::pins::LIBRARY_CHANNEL_NAME.into(),
            },
            object_id: "lib1".into(),
            attachment_object_ids: Vec::new(),
            origin: None,
            pinned_at: "2026-12-01T00:00:00.000Z".into(),
        };
        crate::pins::write_pin(&me.doc, me.author_id, &me.app_key, &pin)
            .await
            .expect("pin");

        let labels = crate::slabs::labels(&me.doc, &me.blobs, me.author_id, &me.app_key)
            .await
            .expect("labels");
        assert_eq!(labels["post1"], "Mine · Hello");
        assert_eq!(labels["photo"], "Mine · Hello · a.png");
        assert_eq!(labels["post2"], "Mine · words go here");
        assert_eq!(labels["av1"], "Mine · avatar");
        assert_eq!(
            labels["lib1"],
            format!("{} · Notes", crate::pins::LIBRARY_CHANNEL_NAME)
        );
    }

    /// A VISIT IS A READ: somebody named by their did and a channel by its key go to the
    /// visits through the same envelope as every other read.
    #[tokio::test]
    async fn the_person_and_channel_by_key_reads_reach_the_visits() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let gestures = crate::GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: Default::default(),
        };
        let net = crate::api::ReadNetwork {
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            readers: None,
        };
        async fn ask(
            gestures: &crate::GestureContext,
            request: serde_json::Value,
            net: Option<&crate::api::ReadNetwork>,
        ) -> serde_json::Value {
            serde_json::from_str(
                &crate::api::read_with(gestures, net, &request.to_string(), NOW).await,
            )
            .unwrap()
        }

        // This identity is answered from nothing, as `look_up_person` answers it — which is
        // only reached through the read, and needs no network to reach.
        for view in [false, true] {
            let answer = ask(
                &gestures,
                serde_json::json!({ "read": "person", "did": me.did, "view": view }),
                Some(&net),
            )
            .await;
            assert_eq!(
                answer,
                serde_json::json!({ "ok": {
                    "kind": "unreachable",
                    "reason": "this identity is not read over the network",
                } }),
            );
        }

        let bad = ask(
            &gestures,
            serde_json::json!({ "read": "channel-by-key", "channelKey": "nope", "author": me.did }),
            Some(&net),
        )
        .await;
        assert_eq!(bad["error"]["kind"], "invalid");

        let key = pin_crypto::channel_key_to_base64(&me.channel_key());
        let unnetworked = ask(
            &gestures,
            serde_json::json!({ "read": "channel-by-key", "channelKey": key, "author": me.did }),
            None,
        )
        .await;
        assert_eq!(unnetworked["error"]["message"], "no Sia session here");
    }
}
