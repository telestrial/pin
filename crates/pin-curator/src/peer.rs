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
pub(crate) enum Source {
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
pub(crate) type Read = (Vec<TxtRecord>, Option<Vec<u8>>, Source);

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

/// A pointer as read: the URL it names and the object a peer served beside it — `None` when
/// it names no URL, which is what an absent pointer reads as, whoever answered — and where
/// the answer came from.
pub(crate) type PointerRead = (Option<(String, Option<Vec<u8>>)>, Source);

/// Read a pointer's URL the way [`read_packet`] reads its packet.
pub(crate) async fn read_pointer<D>(
    endpoint: Option<&Endpoint>,
    addrs: &[EndpointAddr],
    key: &str,
    url_in: fn(&[TxtRecord]) -> Option<String>,
    dht: D,
) -> Result<PointerRead, String>
where
    D: std::future::Future<Output = Result<Vec<TxtRecord>, String>>,
{
    let (records, object, from) = read_packet(endpoint, addrs, key, dht).await?;
    Ok((url_in(&records).map(|url| (url, object)), from))
}

enum Either<P, D> {
    Peer(P),
    Dht(D),
}

/// Where the crawl last read this person to be dialable. Empty for anyone it has not read.
/// Any tier: a stale address costs a dial that fails, and the DHT is behind it.
pub(crate) async fn addrs_of(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    did: &str,
) -> Vec<EndpointAddr> {
    crate::discover::read_directory(doc, blobs, author_id, did)
        .await
        .map(|record| {
            record
                .reach
                .iter()
                .filter_map(crate::instance::dial_addr)
                .collect()
        })
        .unwrap_or_default()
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
