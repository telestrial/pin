//! How far this identity has seen what each of its instances took in.
//!
//! Every record somebody else made about this identity carries a receipt — the instance
//! that first held it and that instance's clock (`receipts`). Whether you have seen one is
//! then asked of that instance's mark alone: unread when its stamp is newer than the mark
//! for the instance that stamped it, or when that instance has no mark. A single cursor
//! could not answer it, because stamps from two devices share no clock, and a record one
//! device held at 10:00 that synced to another after it was marked at 10:05 would fall
//! behind the mark and never be shown.
//!
//! A mark only moves forward. Seeing something on one device moves the mark for the
//! instance that received it, wherever that instance is, and the doc carries the mark back
//! to it. What is lost when two devices mark the same instance at once is one of the two
//! advances, which shows something again rather than hiding it.

use std::collections::BTreeMap;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::receipts::{held_at, Held};

/// One instance's mark.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
struct Mark {
    /// The newest receipt stamp from this instance that has been shown — its own clock, so
    /// compared only with its own stamps.
    at: String,
}

/// Move the marks forward to `marks`, instance to stamp. Answers how many were written.
///
/// A mark already at or past the one given is left alone, so seeing nothing new writes
/// nothing — each write is announced to every instance syncing the doc and taken by the
/// next snapshot. A mark whose bytes have not arrived is overwritten: what it held cannot
/// be compared, and if it was further on, the cost is showing a few things again.
///
/// Stamps are compared as strings, which orders them because one instance writes all of
/// its own in one format.
pub async fn mark_seen(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    marks: &BTreeMap<String, String>,
) -> Result<usize, String> {
    let mut written = 0;
    for (instance, at) in marks {
        let behind =
            match held_at(doc, blobs, author_id, pin_derive::SEEN_COLLECTION, instance).await? {
                Held::Absent | Held::Pending => true,
                Held::Bytes(bytes) => match serde_json::from_slice::<Mark>(&bytes) {
                    Ok(held) => held.at < *at,
                    // Unreadable is not ahead: replacing it is the only way it ever reads again.
                    Err(_) => true,
                },
            };
        if !behind {
            continue;
        }
        let value = serde_json::to_vec(&Mark { at: at.clone() })
            .map_err(|e| format!("encode mark: {e}"))?;
        crate::write_record(doc, author_id, pin_derive::SEEN_COLLECTION, instance, value).await?;
        written += 1;
    }
    Ok(written)
}

/// Every instance's mark, instance to stamp.
///
/// An instance whose mark will not read is left out, which counts everything it took in as
/// unread — the direction that shows too much rather than too little.
pub async fn read_seen(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for instance in crate::list_rkeys(doc, author_id, pin_derive::SEEN_COLLECTION).await? {
        if let Held::Bytes(bytes) = held_at(
            doc,
            blobs,
            author_id,
            pin_derive::SEEN_COLLECTION,
            &instance,
        )
        .await?
        {
            if let Ok(mark) = serde_json::from_slice::<Mark>(&bytes) {
                out.insert(instance, mark.at);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    const DESKTOP: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
    const PHONE: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";

    fn marks(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(i, at)| (i.to_string(), at.to_string()))
            .collect()
    }

    async fn mark(who: &Identity, pairs: &[(&str, &str)]) -> usize {
        mark_seen(&who.doc, &who.blobs, who.author_id, &marks(pairs))
            .await
            .expect("mark")
    }

    async fn seen(who: &Identity) -> BTreeMap<String, String> {
        read_seen(&who.doc, &who.blobs, who.author_id)
            .await
            .expect("read")
    }

    /// EACH INSTANCE HAS ITS OWN MARK, AND ONE MOVING LEAVES THE OTHER WHERE IT WAS.
    #[tokio::test]
    async fn each_instance_is_marked_on_its_own() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        assert!(seen(&john).await.is_empty(), "nothing seen yet");

        assert_eq!(
            mark(
                &john,
                &[
                    (DESKTOP, "2026-10-09T10:00:00.000Z"),
                    (PHONE, "2026-10-09T09:00:00.000Z")
                ]
            )
            .await,
            2
        );
        assert_eq!(mark(&john, &[(PHONE, "2026-10-09T11:00:00.000Z")]).await, 1);
        assert_eq!(
            seen(&john).await,
            marks(&[
                (DESKTOP, "2026-10-09T10:00:00.000Z"),
                (PHONE, "2026-10-09T11:00:00.000Z")
            ]),
        );
    }

    /// A MARK ONLY MOVES FORWARD, AND ONE THAT DOES NOT MOVE WRITES NOTHING.
    ///
    /// A device that has seen less marking after one that has seen more must not take the
    /// mark back, or what the first had seen would read as new again. And opening the page
    /// with nothing new must not write, which the written count shows and the entry's own
    /// timestamp confirms.
    #[tokio::test]
    async fn a_mark_only_moves_forward_and_a_still_one_writes_nothing() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        mark(&john, &[(DESKTOP, "2026-10-09T10:00:00.000Z")]).await;
        let entry = || async {
            john.doc
                .get_exact(
                    john.author_id,
                    pin_derive::record_key(pin_derive::SEEN_COLLECTION, DESKTOP),
                    false,
                )
                .await
                .expect("read")
                .expect("an entry")
                .timestamp()
        };
        let written_at = entry().await;

        assert_eq!(
            mark(&john, &[(DESKTOP, "2026-10-09T09:00:00.000Z")]).await,
            0
        );
        assert_eq!(
            mark(&john, &[(DESKTOP, "2026-10-09T10:00:00.000Z")]).await,
            0
        );
        assert_eq!(entry().await, written_at, "no write happened");
        assert_eq!(
            seen(&john).await,
            marks(&[(DESKTOP, "2026-10-09T10:00:00.000Z")]),
            "the mark stayed where it was",
        );
    }

    /// A MARK WHOSE BYTES HAVE NOT ARRIVED IS LEFT OUT OF THE READING AND REPLACED BY A MARK.
    ///
    /// Left out, so everything that instance took in reads as unread rather than seen; and
    /// replaced, since what it held cannot be compared and the only way it ever reads
    /// again is for something to be written over it.
    #[tokio::test]
    async fn a_mark_with_no_bytes_reads_as_none_and_is_replaced() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.doc
            .set_hash(
                john.author_id,
                pin_derive::record_key(pin_derive::SEEN_COLLECTION, DESKTOP),
                iroh_blobs::Hash::new(b"a mark another instance never sent"),
                32,
            )
            .await
            .expect("an entry with no content");

        assert!(seen(&john).await.is_empty(), "no mark is read from it");
        assert_eq!(
            mark(&john, &[(DESKTOP, "2026-10-09T10:00:00.000Z")]).await,
            1
        );
        assert_eq!(
            seen(&john).await,
            marks(&[(DESKTOP, "2026-10-09T10:00:00.000Z")])
        );
    }
}
