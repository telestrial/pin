//! The two network reads the crawl makes, behind a seam.
//!
//! Reading somebody is exactly this: resolve their key to a packet, download the blob the
//! packet points at. Everything else a pass does — ranking the frontier, choosing whom to
//! re-read, writing a record — is pure, or is a doc write. So these two are the whole of
//! what stands between the crawl's logic and a test of it.
//!
//! The seam exists because of what this crate is for. Pin's substrate decides **who can
//! see whom**, and that is a property of a SEQUENCE — carol becomes visible to john once
//! alice's record lands, and not before. `frontier` can be tested over hand-built records
//! and says nothing about that, because ordering is not visibility. A pass has to actually
//! run, over several identities, against a network they share.
//!
//! Generic rather than `dyn`, so a fake costs no allocation and no new dependency, and so
//! the futures keep whatever Send-ness their target gives them — a browser's are not Send
//! and a boxed trait object would have to pick one answer for both targets.

use pin_pkarr::TxtRecord;

/// Resolving a key, and downloading what it points at.
///
/// The error type is `String` throughout, matching what both primitives already return.
/// It carries the distinction a crawl acts on: an error is UNREACHABLE — the network could
/// not answer — and is never the same as a resolve that succeeded and published nothing.
/// Collapsing the two is the shape that has bitten this repo three times, so an
/// implementation must fail rather than return empty when it could not read.
pub trait Network {
    /// This identity's packet, as the DHT (or a relay) currently answers.
    fn resolve(
        &self,
        did: &str,
    ) -> impl std::future::Future<Output = Result<Vec<TxtRecord>, String>>;

    /// The bytes behind a share URL.
    fn download(&self, url: &str) -> impl std::future::Future<Output = Result<Vec<u8>, String>>;

    /// The newest signed packet this network has verified for a key, as a relay serves it —
    /// what a reader keeps so it can hand it on. `None` when it kept none.
    fn seen_packet(&self, did: &str) -> Option<Vec<u8>> {
        let _ = did;
        None
    }

    /// Ask `owner`'s own instances for the packets they hold for `dids` — people `owner`
    /// names whom this identity has not read — and keep what verifies as ways to reach
    /// them. Only when this network has just read `owner` through one of their instances,
    /// so an owner who is asleep costs nothing. How many were kept; none by default.
    fn ask_named(&self, owner: &str, dids: &[String]) -> impl std::future::Future<Output = usize> {
        let _ = (owner, dids);
        async { 0 }
    }

    /// Whether another instance has handed this network a packet for `did` it still holds —
    /// a way to reach them directly that will not last. None by default.
    fn has_hint(&self, did: &str) -> bool {
        let _ = did;
        false
    }

    /// A pointer `owner` publishes under `key`, the object it names when one of the owner's
    /// own instances served it beside the packet, and where the answer came from. `named`
    /// asks as this identity rather than under the unpublished key, for what is served only
    /// to a member.
    ///
    /// The DHT alone unless an implementation knows where the owner can be dialed.
    fn read_owned(
        &self,
        key: &str,
        owner: &str,
        named: bool,
    ) -> impl std::future::Future<Output = Result<crate::peer::Read, String>> {
        let _ = (owner, named);
        async move {
            self.resolve(key)
                .await
                .map(|records| (records, None, crate::peer::Source::NoPeers))
        }
    }
}

/// The real one: Mainline (or the pkarr relays, by target) and a Sia session.
///
/// Holds the session by `Arc` because that is how every context already carries it, so
/// constructing this is a clone rather than a handoff.
#[derive(Clone)]
pub struct LiveNetwork {
    sia: std::sync::Arc<pin_sia::Session>,
    peers: Option<PeerRoute>,
    /// Directory blobs a person's own instance served beside their packet, by the URL the
    /// packet names, waiting for the download that follows a resolve. Taken on use.
    served: std::sync::Arc<std::sync::Mutex<ServedBlobs>>,
    /// Owners whose own instance answered a read just now, so `ask_named` may ask them
    /// without a dial that would only time out. Taken on use; bounded like `served`.
    answered: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
}

/// How many owners `answered` remembers.
const MAX_ANSWERED: usize = 64;

impl LiveNetwork {
    fn note_answered(&self, owner: &str) {
        if let Ok(mut answered) = self.answered.lock() {
            answered.retain(|o| o != owner);
            answered.push_back(owner.to_string());
            while answered.len() > MAX_ANSWERED {
                answered.pop_front();
            }
        }
    }

    fn take_answered(&self, owner: &str) -> bool {
        let Ok(mut answered) = self.answered.lock() else {
            return false;
        };
        let was = answered.iter().any(|o| o == owner);
        answered.retain(|o| o != owner);
        was
    }
}

/// Blobs handed over by their owner, by URL, until something downloads them.
///
/// A blob from a person's own instance is theirs: the instance was dialed at a node id
/// their signed `_iroh` lists, over a connection that proved it. Bounded, so blobs nobody
/// downloads cannot pile up; past the bound the oldest goes.
#[derive(Default)]
pub(crate) struct ServedBlobs {
    order: std::collections::VecDeque<String>,
    blobs: std::collections::BTreeMap<String, Vec<u8>>,
}

const MAX_SERVED_BLOBS: usize = 64;

impl ServedBlobs {
    pub(crate) fn put(&mut self, url: String, bytes: Vec<u8>) {
        if self.blobs.insert(url.clone(), bytes).is_none() {
            self.order.push_back(url);
        }
        while self.order.len() > MAX_SERVED_BLOBS {
            if let Some(oldest) = self.order.pop_front() {
                self.blobs.remove(&oldest);
            }
        }
    }

    pub(crate) fn take(&mut self, url: &str) -> Option<Vec<u8>> {
        let bytes = self.blobs.remove(url)?;
        self.order.retain(|u| u != url);
        Some(bytes)
    }
}

/// Where `resolve` asks a person's own instances first: the endpoints to dial from, and the
/// doc holding the crawl's record of where each person can be dialed. The crawl reads under
/// the unpublished one; only `read_owned` for a member uses the named one.
#[derive(Clone)]
pub struct PeerRoute {
    pub readers: crate::ReadEndpoints,
    pub doc: iroh_docs::api::Doc,
    pub blobs: iroh_blobs::api::Store,
    pub author_id: iroh_docs::AuthorId,
}

impl LiveNetwork {
    pub fn new(sia: std::sync::Arc<pin_sia::Session>) -> Self {
        Self {
            sia,
            peers: None,
            served: Default::default(),
            answered: Default::default(),
        }
    }

    /// Resolve a did by asking its owner's instances first — the ones the crawl last read
    /// them at — and the DHT otherwise or as well; see `peer::read_packet`. Any other key
    /// has no such record, so it reads the DHT exactly as before.
    pub fn with_peers(mut self, route: PeerRoute) -> Self {
        self.peers = Some(route);
        self
    }

    /// The session underneath, for the paths that still take one directly.
    pub fn sia(&self) -> &std::sync::Arc<pin_sia::Session> {
        &self.sia
    }
}

impl Network for LiveNetwork {
    async fn resolve(&self, did: &str) -> Result<Vec<TxtRecord>, String> {
        let Some(route) = &self.peers else {
            return pin_pkarr::lookup_records(did).await;
        };
        let addrs = crate::peer::addrs_of(&route.doc, &route.blobs, route.author_id, did).await;
        let (records, object, from) = crate::peer::read_packet(
            Some(&route.readers.anyone),
            &addrs,
            did,
            pin_pkarr::lookup_records(did),
        )
        .await?;
        if from == crate::peer::Source::Peer {
            self.note_answered(did);
        }
        // Absent: put back the packet the crawl's record of them holds (`crate::held`).
        // Found needs nothing here, since that record keeps the packet itself.
        if records.is_empty() {
            crate::held::note_absent(&route.doc, &route.blobs, route.author_id, did).await;
        }
        let url = pin_pkarr::rejoin_txt(&records, crate::identity::DIR_PREFIX);
        if let (Some(bytes), false) = (object, url.is_empty()) {
            if let Ok(mut served) = self.served.lock() {
                served.put(url, bytes);
            }
        }
        Ok(records)
    }

    fn seen_packet(&self, did: &str) -> Option<Vec<u8>> {
        pin_pkarr::seen_packet(did)
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        let served = self.served.lock().ok().and_then(|mut s| s.take(url));
        match served {
            Some(bytes) => Ok(bytes),
            None => self.sia.download_item(url).await,
        }
    }

    async fn read_owned(
        &self,
        key: &str,
        owner: &str,
        named: bool,
    ) -> Result<crate::peer::Read, String> {
        let Some(route) = &self.peers else {
            return crate::peer::read_owned(None, None, key, owner).await;
        };
        let endpoint = if named {
            &route.readers.named
        } else {
            &route.readers.anyone
        };
        let doc = Some((&route.doc, &route.blobs, route.author_id));
        let read = crate::peer::read_owned(Some(endpoint), doc, key, owner).await?;
        if read.2 == crate::peer::Source::Peer {
            self.note_answered(owner);
        }
        Ok(read)
    }

    async fn ask_named(&self, owner: &str, dids: &[String]) -> usize {
        let Some(route) = &self.peers else {
            return 0;
        };
        if dids.is_empty() || !self.take_answered(owner) {
            return 0;
        }
        let addrs = crate::peer::addrs_of(&route.doc, &route.blobs, route.author_id, owner).await;
        // Under the unpublished key: a packet is no secret, so asking needs no identity.
        crate::peer::ask_packets(&route.readers.anyone, &addrs, dids).await
    }

    fn has_hint(&self, did: &str) -> bool {
        crate::peer::has_hint(did)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_served_blob_answers_one_download_of_its_url_and_the_oldest_go_first() {
        let mut served = ServedBlobs::default();
        served.put("sia://a".into(), b"a".to_vec());
        assert_eq!(served.take("sia://b"), None);
        assert_eq!(served.take("sia://a").as_deref(), Some(&b"a"[..]));
        assert_eq!(served.take("sia://a"), None, "taken once");

        for i in 0..=MAX_SERVED_BLOBS {
            served.put(format!("sia://{i}"), vec![i as u8]);
        }
        assert_eq!(
            served.take("sia://0"),
            None,
            "the oldest went past the bound"
        );
        assert!(served.take(&format!("sia://{MAX_SERVED_BLOBS}")).is_some());
    }

    /// An owner whose own instance just answered may be asked once; one who never answered,
    /// or was already asked, is not — and only the most recent few are remembered.
    #[test]
    fn an_owner_is_asked_once_after_answering_in_person() {
        let net = LiveNetwork::new(std::sync::Arc::new(pin_sia::Session::new()));
        assert!(!net.take_answered("did:dht:carol"));
        net.note_answered("did:dht:carol");
        assert!(net.take_answered("did:dht:carol"));
        assert!(!net.take_answered("did:dht:carol"), "asked once");

        for i in 0..=MAX_ANSWERED {
            net.note_answered(&format!("did:dht:{i}"));
        }
        assert!(!net.take_answered("did:dht:0"), "the oldest is dropped");
        assert!(net.take_answered(&format!("did:dht:{MAX_ANSWERED}")));
    }
}
