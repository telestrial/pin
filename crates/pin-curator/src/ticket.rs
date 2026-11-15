//! Doc tickets, made without `Doc::share`.
//!
//! `Doc::share` calls `start_sync` on the doc every time (iroh-docs 0.101, `doc_share`),
//! and `start_sync` dials every peer iroh-docs has remembered as useful for that doc. A
//! ticket is minted on a timer (the desktop's status poll every ~2 s, the rendezvous and
//! channel-doc loops every pass), so `share` there re-synced with every remembered peer on
//! every tick, and a peer that had gone away, such as a closed browser tab, was dialed
//! again for as long as the process ran. iroh-docs has no way to forget a remembered peer.
//!
//! What `share` did that a ticket needs is put the doc in the sync set: a doc outside it
//! refuses every incoming sync, so its ticket would be useless. `doc_ticket` starts sync
//! only when the doc is not already accepting, then builds the ticket from its two parts,
//! a capability and an address.

use iroh::Endpoint;
use iroh_docs::{
    api::{protocol::AddrInfoOptions, Doc},
    Capability, DocTicket, NamespaceSecret,
};

/// A ticket for `doc` granting `capability`, naming `endpoint` at the addresses it has now:
/// relay and direct, as `share` with `RelayAndAddresses` names them. Puts `doc` in the
/// sync set first when it is not in it, so the ticket is one a peer can sync through.
pub async fn doc_ticket(
    doc: &Doc,
    capability: Capability,
    endpoint: &Endpoint,
) -> Result<DocTicket, String> {
    let accepting = doc
        .status()
        .await
        .map_err(|e| format!("doc status: {e}"))?
        .sync;
    if !accepting {
        doc.start_sync(vec![])
            .await
            .map_err(|e| format!("start sync: {e}"))?;
    }
    Ok(DocTicket::new(
        capability,
        vec![AddrInfoOptions::RelayAndAddresses.apply(&endpoint.addr())],
    ))
}

/// The write capability for this identity's own doc, derived as the doc's namespace is.
pub fn own_doc_capability(app_key: &[u8; 32]) -> Capability {
    Capability::Write(NamespaceSecret::from_bytes(&pin_derive::hkdf32(
        app_key,
        pin_derive::NS_INFO,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh_docs::api::protocol::ShareMode;
    use std::time::Duration;

    struct Node {
        doc: Doc,
        docs: iroh_docs::protocol::Docs,
        author: iroh_docs::AuthorId,
        router: iroh::protocol::Router,
    }

    /// A doc engine served on a local endpoint, holding the doc for `app_key`.
    async fn node(app_key: &[u8; 32]) -> Node {
        use iroh_blobs::store::mem::MemStore;
        use iroh_docs::protocol::Docs;
        use iroh_gossip::net::Gossip;

        let endpoint = Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .expect("bind");
        let blobs = MemStore::default();
        let gossip = Gossip::builder().spawn(endpoint.clone());
        let docs = Docs::memory()
            .spawn(endpoint.clone(), (*blobs).clone(), gossip.clone())
            .await
            .expect("docs");
        let router = iroh::protocol::Router::builder(endpoint.clone())
            .accept(
                iroh_blobs::ALPN,
                iroh_blobs::BlobsProtocol::new(&blobs, None),
            )
            .accept(iroh_gossip::ALPN, gossip)
            .accept(iroh_docs::ALPN, docs.clone())
            .spawn();
        let author = docs.api().author_default().await.expect("author");
        let doc = docs
            .api()
            .import_namespace(own_doc_capability(app_key))
            .await
            .expect("namespace");
        Node {
            doc,
            docs,
            author,
            router,
        }
    }

    /// The ticket is the one `share` would have made: same capability, same addresses.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_ticket_matches_what_share_makes() {
        let app_key = [21u8; 32];
        let n = node(&app_key).await;
        let endpoint = n.router.endpoint();

        let shared = n
            .doc
            .share(ShareMode::Write, AddrInfoOptions::RelayAndAddresses)
            .await
            .expect("share");
        let made = doc_ticket(&n.doc, own_doc_capability(&app_key), endpoint)
            .await
            .expect("ticket");
        assert_eq!(made.to_string(), shared.to_string(), "write ticket");

        let shared = n
            .doc
            .share(ShareMode::Read, AddrInfoOptions::RelayAndAddresses)
            .await
            .expect("share");
        let made = doc_ticket(&n.doc, Capability::Read(n.doc.id()), endpoint)
            .await
            .expect("ticket");
        assert_eq!(made.to_string(), shared.to_string(), "read ticket");
    }

    /// A peer importing the ticket of a doc nothing else has started syncing gets its
    /// entries: the ticket puts the doc in the sync set, as `share` did.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_peer_syncs_through_a_ticket_of_a_doc_not_yet_syncing() {
        let app_key = [22u8; 32];
        let server = node(&app_key).await;
        server
            .doc
            .set_bytes(server.author, b"k".to_vec(), b"v".to_vec())
            .await
            .expect("write");
        assert!(!server.doc.status().await.expect("status").sync);

        let ticket = doc_ticket(
            &server.doc,
            own_doc_capability(&app_key),
            server.router.endpoint(),
        )
        .await
        .expect("ticket");

        let peer = node(&app_key).await;
        peer.doc.start_sync(ticket.nodes).await.expect("sync");
        let mut arrived = false;
        for _ in 0..100 {
            if peer
                .doc
                .get_one(iroh_docs::store::Query::single_latest_per_key().key_exact(b"k"))
                .await
                .expect("read")
                .is_some()
            {
                arrived = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(arrived, "the peer never received the server's entry");
        drop((server.docs, peer.docs));
    }
}
