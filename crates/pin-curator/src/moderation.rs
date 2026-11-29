//! Who this identity has muted and blocked.
//!
//! A mute hides a person, or one of their channels, from this identity's own view. A block
//! is a person muted and also left out of what this identity's channels publish, with
//! nothing they do while it stands taken in. Both are private: only this identity's own
//! Curator acts on them, so publishing either list would buy nothing and make a
//! surveillance surface of it. They live in the doc, which syncs to this identity's other
//! instances and is mirrored to Sia whole, and never in the directory.
//!
//! One record per person or channel rather than one list, because the doc keeps one value
//! per key: a block made on the phone and a mute made on the desktop at the same moment
//! would otherwise lose one of the two.
//!
//! WHAT A RECORD SAYS IS ITS PRESENCE. The value carries only when it was made, so an
//! entry whose bytes have not arrived, or will not read, still counts — a block that came
//! undone because its value was unreadable would let in everything it was keeping out.

use std::collections::{BTreeMap, BTreeSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::receipts::{held_at, Held};

/// When a mute was made.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
struct Made {
    at: String,
}

/// A block: when it was made, and what making it took away, so lifting it can put that back.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Block {
    /// The line between what an unblock restores and what was dropped while it stood.
    pub at: String,
    pub undo: Undo,
}

/// What a block took away from this identity's own relations with the person blocked.
///
/// Only what has no single writer to rebuild it. A pin endorsement is derived from the pins
/// held, so it comes back on its own; these do not. Worked out by the Curator when the block
/// runs (`pending::block`), and replayed by the unblock.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Undo {
    /// Whether they were followed as a person.
    pub person: bool,
    /// Their channels this identity followed.
    pub follows: Vec<FollowEdge>,
    /// Likes on their things, as what was liked.
    pub likes: Vec<UndoneLike>,
    /// This identity's reposts of their things, as which channel carried which.
    pub reposts: Vec<UndoneRepost>,
    /// Channels of this identity's they were removed from — offered back as invitations,
    /// since a removal re-keys the channel and a seat cannot simply return.
    pub members: Vec<String>,
    /// Their members-only channels this identity left — offered back as requests, since
    /// getting in again is theirs to approve.
    pub left: Vec<LeftChannel>,
}

/// A channel followed: whose, and which.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FollowEdge {
    #[serde(rename = "didDht")]
    pub did_dht: String,
    #[serde(rename = "channelID")]
    pub channel_id: String,
}

/// A like a block withdrew: what was liked, and the version liked — the content hash the
/// like signs, so the one put back is the one taken.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UndoneLike {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
    #[serde(
        rename = "contentHash",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<String>,
}

/// A repost a block took out: which of this identity's channels carried it, what, and the
/// version its endorsement signed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct UndoneRepost {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    pub repost: pin_manifest::RepostRef,
    #[serde(
        rename = "contentHash",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub content_hash: Option<String>,
}

/// One of their members-only channels a block left: enough to ask to join again.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct LeftChannel {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "channelKey")]
    pub channel_key: String,
    #[serde(rename = "didDht")]
    pub did_dht: String,
    pub name: String,
}

/// Everything muted and blocked, as this instance's doc holds it.
#[derive(Serialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moderation {
    /// Blocked people, did to the block. `None` when the record's value has not arrived or
    /// will not read: still blocked, with what it took away not yet known here.
    pub blocked: BTreeMap<String, Option<Block>>,
    pub muted_people: BTreeSet<String>,
    pub muted_channels: BTreeSet<String>,
}

/// Put `id` on `list` (`on`) or take it off, as of `at` — one entry point for the bindings,
/// so both platforms name the lists the same way. `list` is a collection name: `block`,
/// `mute-person` or `mute-channel`. Answers whether anything was written; taking off is
/// always reported as written, since a delete of nothing is not told apart.
///
/// Not for blocks, which are the `block` and `unblock` commands' (`pending::block`).
pub async fn set(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    list: &str,
    id: &str,
    on: bool,
    at: &str,
) -> Result<bool, String> {
    match (list, on) {
        (pin_derive::BLOCK_COLLECTION, _) => {
            Err("a block is made and lifted by the block and unblock commands".to_string())
        }
        (pin_derive::MUTE_PERSON_COLLECTION, true) => {
            mute_person(doc, blobs, author_id, id, at).await
        }
        (pin_derive::MUTE_PERSON_COLLECTION, false) => {
            unmute_person(doc, author_id, id).await.map(|_| true)
        }
        (pin_derive::MUTE_CHANNEL_COLLECTION, true) => {
            mute_channel(doc, blobs, author_id, id, at).await
        }
        (pin_derive::MUTE_CHANNEL_COLLECTION, false) => {
            unmute_channel(doc, author_id, id).await.map(|_| true)
        }
        _ => Err(format!("not a moderation list: {list}")),
    }
}

/// The collections the lists live in — what a reader watches to know when to read again.
pub const COLLECTIONS: [&str; 3] = [
    pin_derive::BLOCK_COLLECTION,
    pin_derive::MUTE_PERSON_COLLECTION,
    pin_derive::MUTE_CHANNEL_COLLECTION,
];

/// Block `did`, as of `at`. Answers whether anything was written.
///
/// A block already standing is left as it is, because when it was made is the line between
/// what an unblock restores and what was dropped while it stood: blocking again must not
/// move that line forward and quietly lose what came before it.
pub async fn block(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    did: &str,
    at: &str,
    undo: &Undo,
) -> Result<bool, String> {
    person(did)?;
    if !matches!(
        held_at(doc, blobs, author_id, pin_derive::BLOCK_COLLECTION, did).await?,
        Held::Absent
    ) {
        return Ok(false);
    }
    let value = serde_json::to_vec(&Block {
        at: at.to_string(),
        undo: undo.clone(),
    })
    .map_err(|e| format!("encode block: {e}"))?;
    crate::write_record(doc, author_id, pin_derive::BLOCK_COLLECTION, did, value).await?;
    Ok(true)
}

/// Lift the block on `did`.
pub async fn unblock(doc: &Doc, author_id: AuthorId, did: &str) -> Result<(), String> {
    person(did)?;
    crate::delete_record(doc, author_id, pin_derive::BLOCK_COLLECTION, did).await
}

/// Mute `did`, as of `at`. Answers whether anything was written.
pub async fn mute_person(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    did: &str,
    at: &str,
) -> Result<bool, String> {
    person(did)?;
    make(
        doc,
        blobs,
        author_id,
        pin_derive::MUTE_PERSON_COLLECTION,
        did,
        at,
    )
    .await
}

/// Unmute `did`.
pub async fn unmute_person(doc: &Doc, author_id: AuthorId, did: &str) -> Result<(), String> {
    person(did)?;
    crate::delete_record(doc, author_id, pin_derive::MUTE_PERSON_COLLECTION, did).await
}

/// Mute the channel `channel_id`, as of `at`. Answers whether anything was written.
pub async fn mute_channel(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    channel_id: &str,
    at: &str,
) -> Result<bool, String> {
    channel(channel_id)?;
    make(
        doc,
        blobs,
        author_id,
        pin_derive::MUTE_CHANNEL_COLLECTION,
        channel_id,
        at,
    )
    .await
}

/// Unmute the channel `channel_id`.
pub async fn unmute_channel(
    doc: &Doc,
    author_id: AuthorId,
    channel_id: &str,
) -> Result<(), String> {
    channel(channel_id)?;
    crate::delete_record(
        doc,
        author_id,
        pin_derive::MUTE_CHANNEL_COLLECTION,
        channel_id,
    )
    .await
}

/// Everything muted and blocked.
pub async fn read_moderation(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
) -> Result<Moderation, String> {
    let mut out = Moderation::default();
    for did in crate::list_rkeys(doc, author_id, pin_derive::BLOCK_COLLECTION).await? {
        let held = match held_at(doc, blobs, author_id, pin_derive::BLOCK_COLLECTION, &did).await? {
            Held::Bytes(bytes) => serde_json::from_slice::<Block>(&bytes).ok(),
            Held::Absent | Held::Pending => None,
        };
        out.blocked.insert(did, held);
    }
    out.muted_people = crate::list_rkeys(doc, author_id, pin_derive::MUTE_PERSON_COLLECTION)
        .await?
        .into_iter()
        .collect();
    out.muted_channels = crate::list_rkeys(doc, author_id, pin_derive::MUTE_CHANNEL_COLLECTION)
        .await?
        .into_iter()
        .collect();
    Ok(out)
}

/// Write a mute or block record unless one stands at `rkey` already.
async fn make(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    collection: &str,
    rkey: &str,
    at: &str,
) -> Result<bool, String> {
    if !matches!(
        held_at(doc, blobs, author_id, collection, rkey).await?,
        Held::Absent
    ) {
        return Ok(false);
    }
    let value = serde_json::to_vec(&Made { at: at.to_string() })
        .map_err(|e| format!("encode {collection}: {e}"))?;
    crate::write_record(doc, author_id, collection, rkey, value).await?;
    Ok(true)
}

/// A did:dht, refused otherwise: it is a record key, and a key that could carry a
/// separator, or be cut short, could land on or under somebody else's.
pub(crate) fn person(did: &str) -> Result<(), String> {
    let id = did
        .strip_prefix("did:dht:")
        .ok_or_else(|| format!("not a did:dht: {did}"))?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("not a did:dht: {did}"));
    }
    Ok(())
}

/// A channelID, for the same reason.
fn channel(channel_id: &str) -> Result<(), String> {
    if channel_id.is_empty() || !channel_id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("not a channelID: {channel_id}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    const ALICE: &str = "did:dht:alicealicealicealicealicealicealicealicealicealic";
    const BOB: &str = "did:dht:bobbobbobbobbobbobbobbobbobbobbobbobbobbobbobbobbob";
    const CHANNEL: &str = "chanchanchanchan";
    const EARLY: &str = "2026-10-14T10:00:00.000Z";
    const LATE: &str = "2026-10-14T11:00:00.000Z";

    /// Something a block took away, so a test can tell it was kept.
    fn undo() -> Undo {
        Undo {
            person: true,
            follows: vec![FollowEdge {
                did_dht: ALICE.into(),
                channel_id: CHANNEL.into(),
            }],
            ..Undo::default()
        }
    }

    async fn read(who: &Identity) -> Moderation {
        read_moderation(&who.doc, &who.blobs, who.author_id)
            .await
            .expect("read")
    }

    /// EACH LIST HOLDS WHAT WAS PUT IN IT AND LETS GO OF WHAT WAS TAKEN OUT.
    #[tokio::test]
    async fn mutes_and_blocks_come_and_go() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        assert_eq!(read(&john).await, Moderation::default(), "nothing yet");

        let (doc, blobs, me) = (&john.doc, &john.blobs, john.author_id);
        assert!(block(doc, blobs, me, ALICE, EARLY, &undo())
            .await
            .expect("block"));
        assert!(mute_person(doc, blobs, me, BOB, EARLY).await.expect("mute"));
        assert!(mute_channel(doc, blobs, me, CHANNEL, EARLY)
            .await
            .expect("mute channel"));
        let held = read(&john).await;
        assert_eq!(
            held.blocked,
            BTreeMap::from([(
                ALICE.to_string(),
                Some(Block {
                    at: EARLY.to_string(),
                    undo: undo(),
                })
            )]),
            "what the block took away is kept with it"
        );
        assert_eq!(held.muted_people, BTreeSet::from([BOB.to_string()]));
        assert_eq!(held.muted_channels, BTreeSet::from([CHANNEL.to_string()]));

        unblock(doc, me, ALICE).await.expect("unblock");
        unmute_person(doc, me, BOB).await.expect("unmute");
        unmute_channel(doc, me, CHANNEL)
            .await
            .expect("unmute channel");
        assert_eq!(read(&john).await, Moderation::default(), "all lifted");
    }

    /// BLOCKING AGAIN KEEPS WHEN THE BLOCK WAS FIRST MADE.
    ///
    /// That moment decides what an unblock brings back, so a second press must not move it.
    #[tokio::test]
    async fn blocking_again_keeps_the_first_moment() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (doc, blobs, me) = (&john.doc, &john.blobs, john.author_id);
        assert!(block(doc, blobs, me, ALICE, EARLY, &undo())
            .await
            .expect("block"));
        assert!(!block(doc, blobs, me, ALICE, LATE, &Undo::default())
            .await
            .expect("again"));
        assert_eq!(
            read(&john).await.blocked[ALICE],
            Some(Block {
                at: EARLY.to_string(),
                undo: undo(),
            }),
            "nor what it took away",
        );
    }

    /// A BLOCK WHOSE BYTES HAVE NOT ARRIVED STILL STANDS.
    ///
    /// Another instance's block syncs its entry ahead of its content. Reading that as no
    /// block would let in everything it keeps out until the bytes turned up.
    #[tokio::test]
    async fn a_block_with_no_bytes_still_stands() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.doc
            .set_hash(
                john.author_id,
                pin_derive::record_key(pin_derive::BLOCK_COLLECTION, ALICE),
                iroh_blobs::Hash::new(b"a block another instance never sent"),
                32,
            )
            .await
            .expect("an entry with no content");
        assert_eq!(
            read(&john).await.blocked,
            BTreeMap::from([(ALICE.to_string(), None)])
        );
        assert!(
            !block(&john.doc, &john.blobs, john.author_id, ALICE, LATE, &undo())
                .await
                .expect("block"),
            "a pending block is not overwritten with a later moment",
        );
    }

    /// `set` REACHES EACH LIST BY ITS COLLECTION NAME AND REFUSES ANY OTHER.
    #[tokio::test]
    async fn set_reaches_each_list_by_name() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (doc, blobs, me) = (&john.doc, &john.blobs, john.author_id);
        assert!(
            set(doc, blobs, me, "block", ALICE, true, EARLY)
                .await
                .is_err(),
            "a block is made by the block command, never through here"
        );
        assert!(block(doc, blobs, me, ALICE, EARLY, &undo())
            .await
            .expect("block"));
        assert!(set(doc, blobs, me, "mute-person", BOB, true, EARLY)
            .await
            .expect("mute"));
        assert!(set(doc, blobs, me, "mute-channel", CHANNEL, true, EARLY)
            .await
            .expect("mute channel"));
        assert!(set(doc, blobs, me, "follow", ALICE, true, EARLY)
            .await
            .is_err());
        let held = read(&john).await;
        assert!(held.blocked.contains_key(ALICE));
        assert!(held.muted_people.contains(BOB));
        assert!(held.muted_channels.contains(CHANNEL));

        assert!(
            set(doc, blobs, me, "block", ALICE, false, LATE)
                .await
                .is_err(),
            "and lifted by the unblock command"
        );
        assert!(read(&john).await.blocked.contains_key(ALICE));
        unblock(doc, me, ALICE).await.expect("unblock");
        assert!(read(&john).await.blocked.is_empty());
    }

    /// THE JSON THE FRONTEND READS HAS EXACTLY THESE KEYS.
    ///
    /// A field name crossing the seam is invisible to both compilers.
    #[test]
    fn the_json_keys_are_the_frontends() {
        let json = serde_json::to_value(Moderation::default()).expect("encode");
        let keys: Vec<&str> = json
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["blocked", "mutedChannels", "mutedPeople"]);
        let block = serde_json::to_value(Block {
            at: EARLY.to_string(),
            undo: Undo::default(),
        })
        .expect("encode");
        let keys_of = |v: &serde_json::Value| -> Vec<String> {
            v.as_object().expect("an object").keys().cloned().collect()
        };
        assert_eq!(keys_of(&block), ["at", "undo"]);
        assert_eq!(
            keys_of(&block["undo"]),
            ["follows", "left", "likes", "members", "person", "reposts"]
        );
    }

    /// ONLY A WELL-FORMED KEY IS WRITTEN.
    #[tokio::test]
    async fn a_malformed_key_is_refused() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (doc, blobs, me) = (&john.doc, &john.blobs, john.author_id);
        for bad in ["", "did:dht:", "did:web:x", "did:dht:a/b", "alice"] {
            assert!(
                block(doc, blobs, me, bad, EARLY, &undo()).await.is_err(),
                "{bad}"
            );
            assert!(
                mute_person(doc, blobs, me, bad, EARLY).await.is_err(),
                "{bad}"
            );
        }
        for bad in ["", "a/b", "a:b"] {
            assert!(
                mute_channel(doc, blobs, me, bad, EARLY).await.is_err(),
                "{bad}"
            );
        }
        assert_eq!(read(&john).await, Moderation::default());
    }
}
