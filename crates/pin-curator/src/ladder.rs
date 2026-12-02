//! The order every read of a pointer walks, and how current its answer is.
//!
//! A pointer lives only while its owner's instances re-sign it: Mainline forgets a record
//! about two hours after the last signature. The object it named stays on Sia. So an author
//! who has been offline for a while leaves a channel whose pointer reads absent while every
//! byte of it is still there, and a URL this identity read earlier is exactly what the
//! pointer would have said, since an author who is offline cannot commit anything newer.
//!
//! The order, one rung after another, stopping at the first that answers:
//!
//! 1. the owner's own instances (`get`), then the DHT — both through
//!    [`Network::read_owned`](crate::net::Network::read_owned). An answer naming a URL is
//!    [`Freshness::Fresh`]; one naming [`pin_channel::DELETED_POINTER`] ends the read, since
//!    the author said it is gone.
//! 2. a URL this identity holds for the pointer, read earlier — only when rung 1 answered
//!    absent or nobody answered. [`Freshness::Held`].
//!
//! Two more rungs belong to the order and are the caller's, because only some readers have
//! them: this identity's own copy when it is the author (the doc holds every own manifest),
//! before rung 1, and bytes held whole (`sub/`), after rung 2.
//!
//! The rule the tag carries: only a fresh answer may say what is CURRENT. A held one may be
//! shown, and may be opened and read for what it names, and must never be written back as
//! though the pointer had said it, nor taken as a reason to stop looking.

use pin_pkarr::TxtRecord;
use serde::Serialize;

use crate::net::Network;

/// How current an answer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Freshness {
    /// The pointer said it: the owner's instance or the DHT, now.
    Fresh,
    /// The pointer said nothing, or nobody answered, and this is what this identity read
    /// earlier. At most as new as that read; an author who has committed since is ahead.
    Held,
}

/// Why a read fell through to a held URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missed {
    /// Somebody answered and nothing was published.
    Absent,
    /// Nobody answered.
    Unknown(String),
}

/// What reading a pointer came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pointer {
    /// A URL to open, and how current it is. `served` is the object the owner's instance
    /// handed over beside the pointer, unopened, and only ever on a fresh answer.
    Url {
        url: String,
        served: Option<Vec<u8>>,
        freshness: Freshness,
    },
    /// The owner marked it deleted.
    Deleted,
    /// Nothing at the pointer, and nothing held for it.
    Nothing(Missed),
}

/// Read the pointer `owner` publishes under `key`, falling back to `held` — a URL this
/// identity read for it earlier — when the pointer names nothing.
pub(crate) async fn read_pointer<N: Network>(
    net: &N,
    key: &str,
    owner: &str,
    named: bool,
    url_in: fn(&[TxtRecord]) -> Option<String>,
    held: Option<String>,
) -> Pointer {
    settle(net.read_owned(key, owner, named).await, url_in, held).0
}

/// The order over a pointer as read (`crate::peer::read_owned`, which every read takes) and
/// the URL held for it, with where the answer came from when anything answered. The one
/// place a read becomes a [`Pointer`].
pub(crate) fn settle(
    read: Result<crate::peer::Read, String>,
    url_in: fn(&[TxtRecord]) -> Option<String>,
    held: Option<String>,
) -> (Pointer, Option<crate::peer::Source>) {
    match read {
        Ok((records, served, from)) => match decide(Ok(url_in(&records)), held) {
            // The served object goes with a fresh answer only: it is the pointer's.
            Pointer::Url {
                url,
                freshness: Freshness::Fresh,
                ..
            } => (
                Pointer::Url {
                    url,
                    served,
                    freshness: Freshness::Fresh,
                },
                Some(from),
            ),
            other => (other, Some(from)),
        },
        Err(reason) => (decide(Err(reason), held), None),
    }
}

/// The order itself, over what the pointer answered — the URL it named, `None` when it
/// named nothing, `Err` when nobody answered — and the URL held for it. Pure, so the
/// integration tier's fake reads by the same rule (`pin_core::ladder_decide`).
pub fn decide(pointer: Result<Option<String>, String>, held: Option<String>) -> Pointer {
    let missed = match pointer {
        Ok(Some(url)) if url == pin_channel::DELETED_POINTER => return Pointer::Deleted,
        Ok(Some(url)) => {
            return Pointer::Url {
                url,
                served: None,
                freshness: Freshness::Fresh,
            }
        }
        Ok(None) => Missed::Absent,
        Err(reason) => Missed::Unknown(reason),
    };
    fall_back(missed, held)
}

/// The second rung alone: the pointer named nothing, for the reason `missed`, so a URL held
/// for it stands in. For a caller that needs to see why the pointer missed before the held
/// URL hides it (`crate::gone`).
pub fn fall_back(missed: Missed, held: Option<String>) -> Pointer {
    match held.filter(|url| !url.is_empty() && url != pin_channel::DELETED_POINTER) {
        Some(url) => Pointer::Url {
            url,
            served: None,
            freshness: Freshness::Held,
        },
        None => Pointer::Nothing(missed),
    }
}

/// The manifest URL this identity holds for a channel: where the pull loop last read it
/// from, for a channel this identity reads, else where a visit or the queue last read it.
/// The pull loop's comes first because it re-reads on a cadence and a sighting is only as
/// recent as the last look.
pub(crate) async fn held_manifest_url(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    channel_id: &str,
) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Mark {
        url: String,
    }
    let pulled = crate::read_record(
        doc,
        blobs,
        author_id,
        pin_derive::PULL_COLLECTION,
        channel_id,
    )
    .await
    .ok()
    .flatten()
    .and_then(|raw| serde_json::from_slice::<Mark>(&raw).ok())
    .map(|mark| mark.url);
    if pulled.is_some() {
        return pulled;
    }
    crate::sightings::channel_sighting(doc, blobs, author_id, channel_id)
        .await
        .and_then(|s| s.manifest_url)
}

/// The conversations URL this identity holds for a channel: where the pull loop last read
/// them from, for a channel this identity reads, else where a visit last read them.
pub(crate) async fn held_conversations_url(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    channel_id: &str,
) -> Option<String> {
    let pulled = pulled_url(
        doc,
        blobs,
        author_id,
        pin_derive::THREAD_PULL_COLLECTION,
        channel_id,
    )
    .await;
    if pulled.is_some() {
        return pulled;
    }
    crate::sightings::channel_sighting(doc, blobs, author_id, channel_id)
        .await
        .and_then(|s| s.conversations_url)
}

/// The URL a pull mark in `collection` holds for a channel.
async fn pulled_url(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    collection: &str,
    channel_id: &str,
) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Mark {
        url: String,
    }
    crate::read_record(doc, blobs, author_id, collection, channel_id)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_slice::<Mark>(&raw).ok())
        .map(|mark| mark.url)
}

/// The tallies URL this identity holds for a channel: where the pull loop last read them
/// from, for a channel this identity reads, else where a visit last read them.
pub(crate) async fn held_tallies_url(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    channel_id: &str,
) -> Option<String> {
    let pulled = pulled_url(
        doc,
        blobs,
        author_id,
        pin_derive::TALLY_PULL_COLLECTION,
        channel_id,
    )
    .await;
    if pulled.is_some() {
        return pulled;
    }
    crate::sightings::channel_sighting(doc, blobs, author_id, channel_id)
        .await
        .and_then(|s| s.tallies_url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{FakeNetwork, World};

    const KEY: &str = "pointer-key";

    async fn read(world: &std::sync::Arc<World>, held: Option<&str>) -> Pointer {
        read_pointer(
            &FakeNetwork::new(world),
            KEY,
            "did:dht:owner",
            false,
            pin_channel::manifest_url_in,
            held.map(str::to_string),
        )
        .await
    }

    fn held_url(url: &str) -> Pointer {
        Pointer::Url {
            url: url.into(),
            served: None,
            freshness: Freshness::Held,
        }
    }

    /// A POINTER THAT NAMES A URL IS FRESH, WHATEVER IS HELD.
    #[tokio::test]
    async fn a_pointer_naming_a_url_wins_over_what_is_held() {
        let world = World::new();
        world.put_packet(KEY, pin_channel::manifest_records("sia://new"));
        assert_eq!(
            read(&world, Some("sia://old")).await,
            Pointer::Url {
                url: "sia://new".into(),
                served: None,
                freshness: Freshness::Fresh,
            }
        );
    }

    /// AN ABSENT OR UNANSWERED POINTER FALLS TO THE HELD URL, and with nothing held says
    /// which of the two it was.
    #[tokio::test]
    async fn an_absent_or_unanswered_pointer_falls_to_the_held_url() {
        let world = World::new();
        assert_eq!(read(&world, Some("sia://old")).await, held_url("sia://old"));
        assert_eq!(read(&world, None).await, Pointer::Nothing(Missed::Absent));

        world.make_unreachable(KEY);
        assert_eq!(read(&world, Some("sia://old")).await, held_url("sia://old"));
        assert!(matches!(
            read(&world, None).await,
            Pointer::Nothing(Missed::Unknown(_))
        ));
    }

    /// EVERY READ SETTLES BY ONE RULE: a fresh answer keeps the object a peer served and
    /// says where it came from, an empty or unanswered one falls to the held URL with no
    /// object, and a deleted one ends the read.
    #[test]
    fn a_read_settles_by_one_rule() {
        use crate::peer::Source;
        let url_in = pin_channel::manifest_url_in;
        let read = |url: &str, served: Option<Vec<u8>>, from| {
            Ok((pin_channel::manifest_records(url), served, from))
        };
        let served = Some(b"blob".to_vec());
        assert_eq!(
            settle(
                read("sia://new", served.clone(), Source::Peer),
                url_in,
                Some("sia://old".into())
            ),
            (
                Pointer::Url {
                    url: "sia://new".into(),
                    served,
                    freshness: Freshness::Fresh,
                },
                Some(Source::Peer)
            )
        );
        assert_eq!(
            settle(
                Ok((vec![], Some(b"blob".to_vec()), Source::NoPeers)),
                url_in,
                Some("sia://old".into())
            ),
            (held_url("sia://old"), Some(Source::NoPeers))
        );
        assert_eq!(
            settle(Err("nobody".into()), url_in, Some("sia://old".into())),
            (held_url("sia://old"), None)
        );
        assert_eq!(
            settle(Ok((vec![], None, Source::NoPeers)), url_in, None),
            (Pointer::Nothing(Missed::Absent), Some(Source::NoPeers))
        );
        assert_eq!(
            settle(
                read(pin_channel::DELETED_POINTER, None, Source::NoPeers),
                url_in,
                Some("sia://old".into())
            ),
            (Pointer::Deleted, Some(Source::NoPeers))
        );
    }

    /// A POINTER MARKED DELETED ENDS THE READ: a held URL is not a way around the author
    /// saying the channel is gone.
    #[tokio::test]
    async fn a_deleted_pointer_ends_the_read() {
        let world = World::new();
        world.put_packet(
            KEY,
            pin_channel::manifest_records(pin_channel::DELETED_POINTER),
        );
        assert_eq!(read(&world, Some("sia://old")).await, Pointer::Deleted);
    }
}
