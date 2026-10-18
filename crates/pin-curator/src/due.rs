//! Subjects whose tally is owed a fold.
//!
//! A record that moves a count is held first and folded after, and between the two this
//! identity has work outstanding that nothing else records: the record is in the log, the
//! published tally does not yet count it, and an instance that dies there leaves it so until
//! something unrelated folds that subject again. So the subject is marked in the doc BEFORE
//! the record moves and unmarked once its fold has landed, and any instance of this identity
//! that finds a mark — at boot, or when one syncs in from another — folds the subject.
//!
//! The doc says what is left to do; nothing about it lives only on the device doing it. Two
//! instances finishing one fold is harmless, because a fold of the same log publishes the
//! same tally and the write is gated on what it asserts.

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

use crate::{delete_record, list_rkeys, read_record, write_record};

use pin_derive::{fold_due_rkey, parse_fold_due_rkey, FOLD_DUE_COLLECTION};

/// What a mark holds: when it was made and by which instance, so the instance clearing it
/// can tell its own mark from a newer one somebody else wrote over it.
#[derive(Serialize, Deserialize)]
struct Mark<'a> {
    at: &'a str,
    by: &'a str,
}

/// A subject owed a fold, with the bytes of the mark that says so.
pub(crate) struct Due {
    pub subject: String,
    /// `None` when the mark's bytes have not arrived: the subject is still owed a fold, but
    /// the mark cannot be compared, so it is left for whoever can read it.
    pub mark: Option<Vec<u8>>,
}

/// Mark `subject` as owed a fold, answering the bytes written — what {@link clear} needs to
/// recognise this mark later.
pub(crate) async fn mark(
    doc: &Doc,
    author_id: AuthorId,
    subject: &str,
    at: &str,
    by: &str,
) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(&Mark { at, by }).map_err(|e| format!("encode mark: {e}"))?;
    write_record(
        doc,
        author_id,
        FOLD_DUE_COLLECTION,
        &fold_due_rkey(subject),
        bytes.clone(),
    )
    .await?;
    Ok(bytes)
}

/// Unmark `subject` once its fold has landed, if the mark is still `mark`. Answers whether
/// it was removed.
///
/// A mark that has changed was written after the fold this follows read the log, so it
/// names a record that fold may not have counted, and it stays for the fold that will.
pub(crate) async fn clear(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    subject: &str,
    mark: &[u8],
) -> Result<bool, String> {
    let rkey = fold_due_rkey(subject);
    let held = read_record(doc, blobs, author_id, FOLD_DUE_COLLECTION, &rkey).await?;
    if held.as_deref() != Some(mark) {
        return Ok(false);
    }
    delete_record(doc, author_id, FOLD_DUE_COLLECTION, &rkey).await?;
    Ok(true)
}

/// Every subject this identity's doc says is owed a fold.
pub(crate) async fn outstanding(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
) -> Result<Vec<Due>, String> {
    let mut due = Vec::new();
    for rkey in list_rkeys(doc, author_id, FOLD_DUE_COLLECTION).await? {
        let Some(subject) = parse_fold_due_rkey(&rkey) else {
            continue;
        };
        let mark = read_record(doc, blobs, author_id, FOLD_DUE_COLLECTION, &rkey)
            .await
            .ok()
            .flatten();
        due.push(Due {
            subject: subject.to_string(),
            mark,
        });
    }
    Ok(due)
}

#[cfg(test)]
mod tests {
    use crate::testnet::{Identity, World};

    #[tokio::test]
    async fn a_mark_is_listed_until_it_is_cleared() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;

        let mark = super::mark(&me.doc, me.author_id, "post", "2026-10-17T00:00:00Z", "a")
            .await
            .expect("mark");
        let due = super::outstanding(&me.doc, &me.blobs, me.author_id)
            .await
            .expect("list");
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].subject, "post");
        assert_eq!(due[0].mark.as_deref(), Some(&mark[..]));

        assert!(
            super::clear(&me.doc, &me.blobs, me.author_id, "post", &mark)
                .await
                .expect("clear")
        );
        assert!(super::outstanding(&me.doc, &me.blobs, me.author_id)
            .await
            .expect("list")
            .is_empty());
    }

    /// A mark written after the fold read the log names a record that fold may not have
    /// counted, so clearing with the earlier mark leaves it.
    #[tokio::test]
    async fn a_newer_mark_survives_clearing_an_older_one() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;

        let first = super::mark(&me.doc, me.author_id, "post", "2026-10-17T00:00:00Z", "a")
            .await
            .expect("mark");
        super::mark(&me.doc, me.author_id, "post", "2026-10-17T00:00:01Z", "b")
            .await
            .expect("mark again");

        assert!(
            !super::clear(&me.doc, &me.blobs, me.author_id, "post", &first)
                .await
                .expect("clear")
        );
        assert_eq!(
            super::outstanding(&me.doc, &me.blobs, me.author_id)
                .await
                .expect("list")
                .len(),
            1
        );
    }
}
