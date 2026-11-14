//! Ask a peer for a pointer: the requester's half of `get`.
//!
//! What comes back is checked here and nowhere else, because who sent it is not evidence
//! of anything: the packet must verify against the key that was asked for, or it is no
//! answer. The object is handed on unopened — opening it means checking its head against
//! the author a caller expects, which is the same check a Sia download gets and belongs
//! with the caller that knows who that is.
//!
//! Every way this can fail reads as `None`: an address that will not dial, a peer that
//! resets the stream (not held, not allowed, not current — the server does not say
//! which), a reply that is not a packet for this key. A caller then reads the DHT and Sia,
//! which is the floor this never replaces.

use std::time::Duration;

use iroh::{Endpoint, EndpointAddr};
use pin_pkarr::TxtRecord;

/// How long one address gets to answer a dial. Short: a dead address is the common
/// failure, and the DHT is waiting behind it.
const DIAL_TIMEOUT: Duration = Duration::from_secs(4);

/// How long a dialed peer gets to answer the request itself.
const ASK_TIMEOUT: Duration = Duration::from_secs(8);

/// How long the author's peers get before the DHT is asked too. Long enough for a reachable
/// peer to answer through a relay, short enough that an unreachable one costs little more
/// than the DHT would have alone.
const HEAD_START: Duration = Duration::from_millis(1500);

/// A pointer as a peer served it, with the packet verified against its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Served {
    /// The packet's TXT records.
    pub(crate) records: Vec<TxtRecord>,
    /// When the packet was signed, in microseconds, as pkarr stamps it — what a caller
    /// compares against anything else it holds for the key.
    pub(crate) signed_at: u64,
    /// The sealed object the packet names, when the peer held it. Unopened.
    pub(crate) object: Option<Vec<u8>>,
}

/// The two keys a read can dial an author's instances with.
///
/// `anyone` is unpublished: no `_iroh` names it, so the instance it reaches learns that
/// somebody read and not who. A stand-in for reading anonymously, and only against the app:
/// a direct connection still shows the reader's address, which anyone can match against an
/// identity's published instances. `named` is this identity's published endpoint, for what
/// is served only to a member or to this identity's own instances.
#[derive(Clone)]
pub struct ReadEndpoints {
    pub anyone: Endpoint,
    pub named: Endpoint,
}

impl ReadEndpoints {
    /// The key a read of `channel_id` goes out under: the named one when this identity reads
    /// it as a member or as its author, the unpublished one otherwise. A wrong guess toward
    /// `anyone` costs a refusal and a read from the DHT, never an identity shown.
    pub(crate) async fn for_channel(
        &self,
        holdings: &crate::Holdings<'_>,
        channel_id: &str,
        author: &str,
    ) -> &Endpoint {
        if holdings.app_key.map(crate::own_did).as_deref() == Some(author) {
            return &self.named;
        }
        if let Some((doc, blobs, author_id)) = holdings.doc {
            if let Ok(Some(_)) = crate::read_record(
                doc,
                blobs,
                author_id,
                pin_derive::MEMBERSHIP_COLLECTION,
                channel_id,
            )
            .await
            {
                return &self.named;
            }
        }
        &self.anyone
    }
}

/// Ask each address in turn for `key`, and return the first verified answer.
pub(crate) async fn ask(endpoint: &Endpoint, at: &[EndpointAddr], key: &str) -> Option<Served> {
    for addr in at {
        if let Some(served) = ask_one(endpoint, addr.clone(), key).await {
            return Some(served);
        }
    }
    None
}

/// Where a read's answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A peer's answer.
    Peer,
    /// The DHT's, after a peer refused or could not be reached inside the head start.
    PeerRefused,
    /// The DHT's, after a peer was still working when the head start ran out.
    PeerSlow,
    /// The DHT's, with no peer to ask.
    NoPeers,
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Source::Peer => "peer",
            Source::PeerRefused => "dht (peer refused)",
            Source::PeerSlow => "dht (peer slow)",
            Source::NoPeers => "dht (no peers known)",
        })
    }
}

/// A packet as read: its records, the object a peer served beside it, and where it came from.
pub type Read = (Vec<TxtRecord>, Option<Vec<u8>>, Source);

/// Read a packet: from the key's owner's instances when one answers, from the DHT otherwise.
///
/// The packet's records, and the object a peer served beside it — unopened, and absent when
/// the answer came from the DHT or the peer did not hold it. The peers get a head start: an
/// answer inside it is taken, a refusal inside it goes straight to the DHT, and a peer still
/// working when it runs out races the DHT for the first usable answer. The DHT's own answer
/// stands when no peer gives one, absence (no records) and errors included, so this never
/// reads worse than the DHT alone.
pub(crate) async fn read_packet<D>(
    endpoint: Option<&Endpoint>,
    addrs: &[EndpointAddr],
    key: &str,
    dht: D,
) -> Result<Read, String>
where
    D: std::future::Future<Output = Result<Vec<TxtRecord>, String>>,
{
    let read = race(endpoint, addrs, key, dht).await;
    match &read {
        Ok((_, object, from)) => log::debug!(
            "curator peer read: {}: {from}{}",
            key.chars().take(8).collect::<String>(),
            if object.is_some() {
                ", with its object"
            } else {
                ""
            }
        ),
        Err(e) => log::debug!(
            "curator peer read: {}: {e}",
            key.chars().take(8).collect::<String>()
        ),
    }
    read
}

async fn race<D>(
    endpoint: Option<&Endpoint>,
    addrs: &[EndpointAddr],
    key: &str,
    dht: D,
) -> Result<Read, String>
where
    D: std::future::Future<Output = Result<Vec<TxtRecord>, String>>,
{
    let Some(endpoint) = endpoint.filter(|_| !addrs.is_empty()) else {
        return Ok((dht.await?, None, Source::NoPeers));
    };
    let peer = async {
        let served = ask(endpoint, addrs, key).await?;
        Some((served.records, served.object))
    };
    let mut peer = std::pin::pin!(peer);
    match n0_future::time::timeout(HEAD_START, &mut peer).await {
        Ok(Some((records, object))) => return Ok((records, object, Source::Peer)),
        Ok(None) => return Ok((dht.await?, None, Source::PeerRefused)),
        Err(_) => {}
    }
    let mut dht = std::pin::pin!(dht);
    let first = n0_future::future::race(async { Either::Peer((&mut peer).await) }, async {
        Either::Dht((&mut dht).await)
    })
    .await;
    match first {
        Either::Peer(Some((records, object))) => Ok((records, object, Source::Peer)),
        Either::Peer(None) => Ok((dht.await?, None, Source::PeerSlow)),
        Either::Dht(Ok(records)) if !records.is_empty() => Ok((records, None, Source::PeerSlow)),
        Either::Dht(other) => match peer.await {
            Some((records, object)) => Ok((records, object, Source::Peer)),
            None => Ok((other?, None, Source::PeerSlow)),
        },
    }
}

/// Read a pointer `owner` publishes under `key`: their own instances, dialed from
/// `endpoint` at the addresses the crawl holds for them in `doc`, raced against the DHT
/// (see [`read_packet`]). The DHT alone with no endpoint or no doc to find them in.
///
/// The one route every pointer read takes — the crawl's network and a page's read alike —
/// so which instances are asked, and from which endpoint, is decided once.
pub(crate) async fn read_owned(
    endpoint: Option<&Endpoint>,
    doc: Option<(
        &iroh_docs::api::Doc,
        &iroh_blobs::api::Store,
        iroh_docs::AuthorId,
    )>,
    key: &str,
    owner: &str,
) -> Result<Read, String> {
    let addrs = match (endpoint, doc) {
        (Some(_), Some((doc, blobs, author_id))) => addrs_of(doc, blobs, author_id, owner).await,
        _ => Vec::new(),
    };
    let read = read_packet(endpoint, &addrs, key, pin_pkarr::lookup_records(key)).await;
    if let (Some((doc, blobs, author_id)), Ok((records, _, _))) = (doc, &read) {
        // Found: keep the owner's packet. Absent — somebody answered, nothing published,
        // which an `Err` (nobody answered) is not — put back what is held (`crate::held`).
        if records.is_empty() {
            crate::held::note_absent(doc, blobs, author_id, key).await;
        } else {
            crate::held::hold(doc, blobs, author_id, key).await;
        }
    }
    read
}

enum Either<P, D> {
    Peer(P),
    Dht(D),
}

/// Where the crawl last read this person to be dialable, or, for somebody it holds no
/// address for, where a packet somebody handed on says they can be — a hint, which the read
/// it leads to replaces. Empty when neither is known. Any tier: a stale address costs a dial
/// that fails, and the DHT is behind it.
pub(crate) async fn addrs_of(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    did: &str,
) -> Vec<EndpointAddr> {
    let held: Vec<EndpointAddr> = crate::discover::read_directory(doc, blobs, author_id, did)
        .await
        .map(|record| {
            record
                .reach
                .iter()
                .filter_map(crate::instance::dial_addr)
                .collect()
        })
        .unwrap_or_default();
    if held.is_empty() {
        hint_addrs(did)
    } else {
        held
    }
}

/// Packets handed on for people this identity holds no address for: where they may be
/// dialed. In memory only and never written anywhere: a hint is somebody else's copy, which
/// may be old, so it is used to reach the person and nothing else. What records them is
/// their own answer, through the read the hint leads to — never this, since a recorded
/// reach also decides whose devices a members-only channel is served to.
static HINTS: std::sync::Mutex<Hints> = std::sync::Mutex::new(Hints::new());

/// How many people `HINTS` holds before it drops the oldest. A hint is only worth keeping
/// until the person it names is read, which their place in the crawl's order decides.
const MAX_HINTS: usize = 4096;

struct Hints {
    by_did: std::collections::BTreeMap<String, (Vec<TxtRecord>, u64)>,
    order: std::collections::VecDeque<String>,
}

impl Hints {
    const fn new() -> Self {
        Hints {
            by_did: std::collections::BTreeMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }
}

/// Keep a verified packet for `did` as a way to reach them, unless a newer one is held.
fn remember_hint(did: &str, records: Vec<TxtRecord>, signed_at: u64) {
    let Ok(mut hints) = HINTS.lock() else {
        return;
    };
    if let Some((_, held_at)) = hints.by_did.get(did) {
        if *held_at >= signed_at {
            return;
        }
    } else {
        hints.order.push_back(did.to_string());
        while hints.order.len() > MAX_HINTS {
            if let Some(oldest) = hints.order.pop_front() {
                hints.by_did.remove(&oldest);
            }
        }
    }
    hints.by_did.insert(did.to_string(), (records, signed_at));
}

/// Whether a handed-on packet for `did` is held. Any held one counts: a packet somebody is
/// still serving is republished at least every couple of hours, so what is held is recent.
pub(crate) fn has_hint(did: &str) -> bool {
    HINTS
        .lock()
        .is_ok_and(|hints| hints.by_did.contains_key(did))
}

/// Where a handed-on packet says `did` can be dialed.
fn hint_addrs(did: &str) -> Vec<EndpointAddr> {
    let Ok(hints) = HINTS.lock() else {
        return Vec::new();
    };
    hints
        .by_did
        .get(did)
        .map(|(records, _)| {
            crate::parse_endpoints(&pin_pkarr::rejoin_txt(
                records,
                crate::identity::IROH_PREFIX,
            ))
            .iter()
            .filter_map(crate::instance::dial_addr)
            .collect()
        })
        .unwrap_or_default()
}

/// Ask a peer at the first of `at` that answers for the packets it holds for `dids`, and keep
/// each that verifies against the identity it was asked for as a way to reach them. Answers
/// for anybody not asked about are ignored. How many were kept.
///
/// Every did is asked about: as many pages as the frame needs (`pin_rpc::packets_pages`),
/// one after another on the one connection. A page the peer does not answer ends the ask —
/// what it already answered is kept, and the rest are read the way they would have been
/// with no hint at all.
pub(crate) async fn ask_packets(
    endpoint: &Endpoint,
    at: &[EndpointAddr],
    dids: &[String],
) -> usize {
    let pages = pin_rpc::packets_pages(dids);
    let Some(first) = pages.first() else {
        return 0;
    };
    for addr in at {
        let Ok(Ok(conn)) =
            n0_future::time::timeout(DIAL_TIMEOUT, endpoint.connect(addr.clone(), pin_rpc::ALPN))
                .await
        else {
            continue;
        };
        // The first page decides whether this address is the one to ask: one that will not
        // answer it is tried no further, and the next address is.
        let Some(reply) = ask_page(&conn, first).await else {
            conn.close(0u32.into(), b"bye");
            continue;
        };
        let mut kept = keep_hints(first, reply);
        let mut answered = first.len();
        for page in &pages[1..] {
            let Some(reply) = ask_page(&conn, page).await else {
                break;
            };
            kept += keep_hints(page, reply);
            answered += page.len();
        }
        conn.close(0u32.into(), b"bye");
        log::debug!(
            "curator peer packets: kept {kept} of {answered} answered, {} asked, in {} page(s)",
            dids.len(),
            pages.len()
        );
        return kept;
    }
    0
}

async fn ask_page(
    conn: &iroh::endpoint::Connection,
    page: &[String],
) -> Option<Vec<(String, Vec<u8>)>> {
    n0_future::time::timeout(ASK_TIMEOUT, pin_rpc::get_packets(conn, page))
        .await
        .ok()
        .flatten()
}

/// Keep each packet in `reply` that verifies against the identity it was asked for, as a
/// hint. How many were kept.
fn keep_hints(asked: &[String], reply: Vec<(String, Vec<u8>)>) -> usize {
    let mut kept = 0;
    for (did, payload) in reply {
        if !asked.contains(&did) {
            continue;
        }
        if let Ok((records, signed_at)) = pin_pkarr::verify_relay_payload(&did, &payload) {
            remember_hint(&did, records, signed_at);
            kept += 1;
        }
    }
    kept
}

async fn ask_one(endpoint: &Endpoint, addr: EndpointAddr, key: &str) -> Option<Served> {
    let conn = n0_future::time::timeout(DIAL_TIMEOUT, endpoint.connect(addr, pin_rpc::ALPN))
        .await
        .ok()?
        .ok()?;
    let reply = n0_future::time::timeout(ASK_TIMEOUT, pin_rpc::get_pointer(&conn, key))
        .await
        .ok()
        .flatten();
    conn.close(0u32.into(), b"bye");
    let reply = reply?;
    let (records, signed_at) = pin_pkarr::verify_relay_payload(key, &reply.packet).ok()?;
    Some(Served {
        records,
        signed_at,
        object: reply.object,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real serve loop on one endpoint, holding one public channel's manifest as its
    /// publish would, and a client asking from another. What 3c serves, read the way 4b
    /// will read it.
    #[tokio::test]
    async fn a_peer_serves_a_public_pointer_that_verifies_and_refuses_the_rest() {
        let world = crate::testnet::World::new();
        let owner = crate::testnet::Identity::new(&world, 31).await;
        let k = [31u8; 32];
        let channel_id = pin_crypto::channel_id(&k);
        owner
            .set_settings(serde_json::json!({
                "myChannels": [{
                    "channelID": channel_id,
                    "channelKey": pin_crypto::channel_key_to_base64(&k),
                    "name": "A channel",
                    "visibility": "public",
                }],
            }))
            .await;
        let seed = pin_derive::channel_locator_seed(&k);
        pin_pkarr::remember_published(
            &pin_pkarr::build_packet(&seed, &pin_channel::manifest_records("sia://m1")).unwrap(),
        );
        let key = pin_pkarr::public_key_from_seed(&seed).unwrap();
        pin_channel::remember_object(
            &key,
            pin_channel::HeldObject {
                channel_id: channel_id.clone(),
                kind: pin_channel::Kind::Manifest,
                public: true,
                blob: "sealed".into(),
                item_url: "sia://m1".into(),
            },
        );
        crate::write_published(
            &owner.doc,
            owner.author_id,
            &pin_derive::published_key(&owner.app_key),
            &pin_derive::published_channel_rkey(&channel_id),
            &crate::PublishedState {
                id: "object".into(),
                url: Some("sia://m1".into()),
                older_id: None,
                fp: None,
            },
        )
        .await;

        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        let serve = crate::run_serve_loop(
            crate::ServeContext {
                doc: owner.doc.clone(),
                blobs: owner.blobs.clone(),
                author_id: owner.author_id,
                app_key: owner.app_key,
            },
            requests,
        );

        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asks = async {
            let served = ask(&client, &[addr.clone()], &key).await;
            let refused = ask(
                &client,
                &[addr.clone()],
                &pin_channel::tallies_locator_key(&k).unwrap(),
            )
            .await;
            (served, refused)
        };
        let (served, refused) = tokio::select! {
            got = asks => got,
            _ = serve => unreachable!("the serve loop outlives the asks"),
        };
        router.shutdown().await.ok();

        let served = served.expect("served");
        assert_eq!(
            pin_channel::manifest_url_in(&served.records).as_deref(),
            Some("sia://m1")
        );
        assert_eq!(served.object.as_deref(), Some(&b"sealed"[..]));
        assert!(served.signed_at > 0);
        assert_eq!(refused, None, "nothing published under the tallies key");
    }

    #[tokio::test]
    async fn a_packet_signed_by_another_key_is_no_answer() {
        // A server answering with somebody else's packet — a mix-up or a lie. It must be
        // refused here, since the caller trusts what this returns as the key's own.
        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        let other = pin_pkarr::build_packet(&[34u8; 32], &pin_channel::manifest_records("sia://x"))
            .unwrap();
        let lie = async {
            while let Some(request) = requests.next().await {
                request.answer(pin_rpc::encode_pointer_reply(&pin_rpc::PointerReply {
                    packet: other.to_relay_payload().to_vec(),
                    object: None,
                }));
            }
        };
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = pin_pkarr::public_key_from_seed(&[33u8; 32]).unwrap();
        let at = [addr];
        let got = tokio::select! {
            got = ask(&client, &at, &asked) => got,
            _ = lie => unreachable!("the server outlives the ask"),
        };
        router.shutdown().await.ok();
        assert_eq!(got, None);
    }

    /// A server answering every `get` with `reply` — a stand-in for a peer, with no doc.
    async fn answering(reply: Option<Vec<u8>>) -> (iroh::protocol::Router, EndpointAddr) {
        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        tokio::spawn(async move {
            while let Some(request) = requests.next().await {
                request.answer(reply.clone());
            }
        });
        (router, addr)
    }

    /// A manifest pointer to `url` under the key `seed` derives, and the key.
    fn manifest_reply(seed: u8, url: &str, object: Option<&[u8]>) -> (String, Vec<u8>) {
        let seed = pin_derive::channel_locator_seed(&[seed; 32]);
        let packet = pin_pkarr::build_packet(&seed, &pin_channel::manifest_records(url)).unwrap();
        let reply = pin_rpc::encode_pointer_reply(&pin_rpc::PointerReply {
            packet: packet.to_relay_payload().to_vec(),
            object: object.map(<[u8]>::to_vec),
        })
        .unwrap();
        (pin_pkarr::public_key_from_seed(&seed).unwrap(), reply)
    }

    /// The race as a pointer read: the URL `url_in` finds in what answered, with the object
    /// a peer served beside it, and where the answer came from.
    async fn read_pointer<D>(
        endpoint: Option<&Endpoint>,
        addrs: &[EndpointAddr],
        key: &str,
        url_in: fn(&[TxtRecord]) -> Option<String>,
        dht: D,
    ) -> Result<(Option<(String, Option<Vec<u8>>)>, Source), String>
    where
        D: std::future::Future<Output = Result<Vec<TxtRecord>, String>>,
    {
        let (records, object, from) = read_packet(endpoint, addrs, key, dht).await?;
        Ok((url_in(&records).map(|url| (url, object)), from))
    }

    /// The DHT as a read sees it: a manifest pointer to `answer` (none for an absence), and
    /// whether it was ever asked.
    fn dht(
        answer: Result<Option<String>, String>,
        asked: &std::sync::atomic::AtomicBool,
    ) -> impl std::future::Future<Output = Result<Vec<TxtRecord>, String>> + '_ {
        async move {
            asked.store(true, std::sync::atomic::Ordering::SeqCst);
            answer.map(|url| {
                url.map(|u| pin_channel::manifest_records(&u))
                    .unwrap_or_default()
            })
        }
    }

    #[tokio::test]
    async fn a_peer_answering_inside_the_head_start_is_taken_and_the_dht_is_not_asked() {
        let (key, reply) = manifest_reply(41, "sia://peer", Some(b"sealed"));
        let (router, addr) = answering(Some(reply)).await;
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = std::sync::atomic::AtomicBool::new(false);
        let got = read_pointer(
            Some(&client),
            &[addr],
            &key,
            pin_channel::manifest_url_in,
            dht(Ok(Some("sia://dht".into())), &asked),
        )
        .await
        .unwrap();
        router.shutdown().await.ok();
        assert_eq!(
            got,
            (
                Some(("sia://peer".into(), Some(b"sealed".to_vec()))),
                Source::Peer
            )
        );
        assert!(!asked.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_peer_that_refuses_hands_the_read_to_the_dht() {
        let (key, _) = manifest_reply(42, "sia://peer", None);
        let (router, addr) = answering(None).await;
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = std::sync::atomic::AtomicBool::new(false);
        let got = read_pointer(
            Some(&client),
            &[addr],
            &key,
            pin_channel::manifest_url_in,
            dht(Ok(Some("sia://dht".into())), &asked),
        )
        .await
        .unwrap();
        router.shutdown().await.ok();
        assert_eq!(got, (Some(("sia://dht".into(), None)), Source::PeerRefused));
    }

    #[tokio::test]
    async fn with_nowhere_to_ask_the_dht_answers_as_it_would_alone() {
        let key = pin_pkarr::public_key_from_seed(&[43u8; 32]).unwrap();
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = std::sync::atomic::AtomicBool::new(false);
        let absent = read_pointer(
            Some(&client),
            &[],
            &key,
            pin_channel::manifest_url_in,
            dht(Ok(None), &asked),
        )
        .await;
        assert_eq!(absent, Ok((None, Source::NoPeers)));
        let unknown = read_pointer(
            None,
            &[],
            &key,
            pin_channel::manifest_url_in,
            dht(Err("nobody answered".into()), &asked),
        )
        .await;
        assert_eq!(unknown, Err("nobody answered".into()));
    }

    #[tokio::test]
    async fn a_peer_that_never_answers_loses_to_the_dht_after_the_head_start() {
        // Dialable and silent: it takes the request and never replies.
        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        let key = pin_pkarr::public_key_from_seed(&[44u8; 32]).unwrap();
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = std::sync::atomic::AtomicBool::new(false);
        let started = std::time::Instant::now();
        let got = read_pointer(
            Some(&client),
            &[addr],
            &key,
            pin_channel::manifest_url_in,
            dht(Ok(Some("sia://dht".into())), &asked),
        )
        .await
        .unwrap();
        let took = started.elapsed();
        router.shutdown().await.ok();
        drop(requests);
        assert_eq!(got, (Some(("sia://dht".into(), None)), Source::PeerSlow));
        assert!(took >= HEAD_START, "the DHT waited out the head start");
        // The stand-in DHT answers at once, so the read ends just after the head start; a
        // read that waited for the peer would end at its ask timeout instead.
        assert!(
            took < HEAD_START + Duration::from_secs(2),
            "did not wait for the peer to give up: took {took:?}"
        );
    }

    #[tokio::test]
    async fn an_address_that_will_not_answer_is_no_answer() {
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        // An endpoint that existed and is gone: its id dials nothing.
        let gone = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = gone.addr();
        gone.close().await;
        let key = pin_pkarr::public_key_from_seed(&[32u8; 32]).unwrap();
        assert_eq!(ask(&client, &[addr], &key).await, None);
    }

    /// A read goes out unnamed unless this identity reads the channel as its author or as a
    /// member, which are the two cases an instance serves only to somebody it recognizes.
    #[tokio::test]
    async fn a_read_is_named_only_as_author_or_member() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 33).await;
        let readers = ReadEndpoints {
            anyone: Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap(),
            named: Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap(),
        };
        let holdings = crate::Holdings {
            doc: Some((&me.doc, &me.blobs, me.author_id)),
            app_key: Some(&me.app_key),
        };
        let pick = |channel: &'static str, author: String| {
            let readers = readers.clone();
            let holdings = crate::Holdings { ..holdings };
            async move { readers.for_channel(&holdings, channel, &author).await.id() }
        };
        let stranger = "did:dht:someone-else".to_string();
        assert_eq!(pick("chan-a", stranger.clone()).await, readers.anyone.id());
        assert_eq!(
            pick("chan-a", crate::own_did(&me.app_key)).await,
            readers.named.id(),
            "as its author"
        );
        crate::write_record(
            &me.doc,
            me.author_id,
            pin_derive::MEMBERSHIP_COLLECTION,
            "chan-b",
            b"{}".to_vec(),
        )
        .await
        .unwrap();
        assert_eq!(
            pick("chan-b", stranger.clone()).await,
            readers.named.id(),
            "as a member"
        );
        assert_eq!(pick("chan-a", stranger).await, readers.anyone.id());
    }
}

#[cfg(test)]
mod packet_tests {
    use super::*;

    /// A did with a real key, and the seed its packets are signed with.
    fn identity(seed: u8) -> (String, [u8; 32]) {
        let app_key = [seed; 32];
        (crate::own_did(&app_key), pin_derive::did_dht_seed(&app_key))
    }

    /// A packet naming one dialable endpoint.
    fn packet_at(seed: &[u8; 32], node: &str) -> Vec<u8> {
        let iroh = crate::encode_endpoints(&[crate::InstanceAddr {
            node_id: node.to_string(),
            relay: Some("https://relay.example.org/".into()),
        }]);
        let records = pin_pkarr::chunk_txt(crate::identity::IROH_PREFIX, &iroh);
        pin_pkarr::build_packet(seed, &records)
            .unwrap()
            .to_relay_payload()
            .to_vec()
    }

    fn record_with(packet: Vec<u8>) -> crate::DirectoryRecord {
        crate::DirectoryRecord {
            endorses: Vec::new(),
            profile: None,
            channels: Vec::new(),
            reach: Vec::new(),
            follows: Vec::new(),
            handle_follows: Vec::new(),
            followers: None,
            enc_key: None,
            url: "sia://held".into(),
            epoch: 1,
            seen_at: String::new(),
            packet: Some(pin_crypto::b64_encode(&packet)),
        }
    }

    /// A HANDED-ON PACKET IS A WAY TO REACH SOMEBODY, AND NOTHING MORE.
    ///
    /// Bob follows carol and dave and holds a packet for each — dave's signed by somebody
    /// else's key, which no honest server would hold but a dishonest one could hand on.
    /// John asks bob's own instance about both, and about frank, whom bob never named.
    /// Carol's packet verifies and becomes a hint: john can dial her where it says, with
    /// nothing written into his doc. Dave's does not verify and is dropped. Once john has
    /// read carol himself, what his own read recorded is where he dials, not the hint.
    #[tokio::test]
    async fn a_verified_packet_becomes_a_hint_and_a_read_replaces_it() {
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 51).await;
        let john = crate::testnet::Identity::new(&world, 52).await;
        let (carol, carol_seed) = identity(53);
        let (dave, _) = identity(54);
        let (_, mallory_seed) = identity(55);
        let (frank, frank_seed) = identity(56);
        let carol_node = iroh::SecretKey::generate().public().to_string();
        bob.set_settings(serde_json::json!({ "handleFollows": [carol, dave] }))
            .await;
        for (did, packet) in [
            (&carol, packet_at(&carol_seed, &carol_node)),
            (&dave, packet_at(&mallory_seed, &carol_node)),
            (&frank, packet_at(&frank_seed, &carol_node)),
        ] {
            crate::discover::record_directory(
                &bob.doc,
                &bob.blobs,
                bob.author_id,
                &bob.app_key,
                did,
                record_with(packet),
            )
            .await;
        }

        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        let serve = crate::run_serve_loop(
            crate::ServeContext {
                doc: bob.doc.clone(),
                blobs: bob.blobs.clone(),
                author_id: bob.author_id,
                app_key: bob.app_key,
            },
            requests,
        );
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let asked = vec![carol.clone(), dave.clone(), frank.clone()];
        let at = [addr];
        let kept = tokio::select! {
            kept = ask_packets(&client, &at, &asked) => kept,
            _ = serve => unreachable!("the serve loop outlives the ask"),
        };
        router.shutdown().await.ok();

        assert_eq!(
            kept, 1,
            "carol's verifies; dave's is not his; frank was never named"
        );
        let at = addrs_of(&john.doc, &john.blobs, john.author_id, &carol).await;
        assert_eq!(
            at.iter().map(|a| a.id.to_string()).collect::<Vec<_>>(),
            vec![carol_node.clone()]
        );
        assert!(addrs_of(&john.doc, &john.blobs, john.author_id, &dave)
            .await
            .is_empty());
        assert!(
            crate::discover::read_directory(&john.doc, &john.blobs, john.author_id, &carol)
                .await
                .is_none(),
            "a hint is never recorded"
        );

        let read_node = iroh::SecretKey::generate().public().to_string();
        let mut read = record_with(packet_at(&carol_seed, &read_node));
        read.reach = vec![crate::InstanceAddr {
            node_id: read_node.clone(),
            relay: Some("https://relay.example.org/".into()),
        }];
        crate::discover::record_directory(
            &john.doc,
            &john.blobs,
            john.author_id,
            &john.app_key,
            &carol,
            read,
        )
        .await;
        let at = addrs_of(&john.doc, &john.blobs, john.author_id, &carol).await;
        assert_eq!(
            at.iter().map(|a| a.id.to_string()).collect::<Vec<_>>(),
            vec![read_node]
        );
    }

    /// EVERYBODY NAMED IS ASKED ABOUT, HOWEVER MANY FRAMES THAT TAKES.
    ///
    /// Bob follows more people than one ask's frame can name, and holds a packet only for
    /// carol, the last of them — so her packet comes back only if the pages after the first
    /// are asked too.
    #[tokio::test]
    async fn an_ask_past_one_frame_reaches_the_later_pages() {
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 58).await;
        let (carol, carol_seed) = identity(59);
        let carol_node = iroh::SecretKey::generate().public().to_string();
        let mut asked: Vec<String> = (0..1_500).map(|i| format!("did:dht:{i:0>52}")).collect();
        asked.push(carol.clone());
        assert!(
            pin_rpc::packets_pages(&asked).len() > 1,
            "more than one frame"
        );
        bob.set_settings(serde_json::json!({ "handleFollows": asked }))
            .await;
        crate::discover::record_directory(
            &bob.doc,
            &bob.blobs,
            bob.author_id,
            &bob.app_key,
            &carol,
            record_with(packet_at(&carol_seed, &carol_node)),
        )
        .await;

        let server = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let addr = server.addr();
        let (service, requests) = pin_rpc::new_get_queue();
        let router = iroh::protocol::Router::builder(server)
            .accept(
                pin_rpc::ALPN,
                pin_rpc::HeyHandler::new(pin_rpc::new_inbox()).with_get(service),
            )
            .spawn();
        let serve = crate::run_serve_loop(
            crate::ServeContext {
                doc: bob.doc.clone(),
                blobs: bob.blobs.clone(),
                author_id: bob.author_id,
                app_key: bob.app_key,
            },
            requests,
        );
        let client = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .unwrap();
        let at = [addr];
        let kept = tokio::select! {
            kept = ask_packets(&client, &at, &asked) => kept,
            _ = serve => unreachable!("the serve loop outlives the ask"),
        };
        router.shutdown().await.ok();
        assert_eq!(kept, 1, "carol's packet, from the last page");
    }

    /// The newest packet handed on for somebody is the hint kept, whatever order they come in.
    #[test]
    fn the_newest_hint_is_kept() {
        let (did, seed) = identity(57);
        let older = iroh::SecretKey::generate().public().to_string();
        let newer = iroh::SecretKey::generate().public().to_string();
        let open = |node: &str| {
            let payload = packet_at(&seed, node);
            std::thread::sleep(std::time::Duration::from_millis(2));
            pin_pkarr::verify_relay_payload(&did, &payload).unwrap()
        };
        let (old_records, old_at) = open(&older);
        let (new_records, new_at) = open(&newer);
        remember_hint(&did, new_records, new_at);
        remember_hint(&did, old_records, old_at);
        assert_eq!(
            hint_addrs(&did)
                .iter()
                .map(|a| a.id.to_string())
                .collect::<Vec<_>>(),
            vec![newer]
        );
    }
}
