//! Holding a record somebody else made about this identity, and letting it go.
//!
//! Both engagement lanes — gestures and comments — keep what others sent in a log, and
//! every write to and delete from those logs goes through here, so that each record held
//! carries a RECEIPT: which of this identity's instances first took it in, and that
//! instance's clock when it did. A receipt is what lets "have you seen this" be answered
//! per instance, which is the only form of the question that survives two devices taking
//! things in before either has synced the other.
//!
//! One named pair rather than a write and a delete at each site, because a create that
//! writes two places wants one inverse: a release that forgot the receipt would leave it
//! standing for a record that is gone, and a return of that record would then be read as
//! long since seen.

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use serde::{Deserialize, Serialize};

/// When a held record was first taken in, and where.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The node id of the instance that took it in.
    pub instance: String,
    /// That instance's clock at the time — comparable only with other stamps from the same
    /// instance, which is all anything reading it asks of it.
    pub at: String,
    /// Whether this is a MENTION: a comment whose words name this identity, made somewhere
    /// other than on its own post or comment. One there is a comment to it, which says
    /// more. Decided when it is taken in, the one point that knows whether it arrived by
    /// being on something of ours or only by naming us; here rather than read off the
    /// record because Activity reads every receipt and only a page of records.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mention: bool,
}

/// Hold `bytes` at `rkey` in `collection`. Answers whether anything was written.
///
/// A record already held byte for byte is left alone: every write is announced to every
/// instance syncing the doc. `receipt` is `None` for this identity's own records, which
/// nobody needs telling about.
///
/// The receipt goes in BEFORE the record and only when no record was held, because the
/// failure in the other order is a record held with no receipt, which no later pass would
/// notice — it would find the record unchanged and write nothing — so it would never be
/// shown. In this order a failure leaves a receipt with no record, which the next pass's
/// hold finds and keeps. A receipt already present is kept too: another instance took the
/// record in first, and its stamp is the true one.
///
/// A record whose entry is here and whose bytes are not is HELD — another instance wrote
/// it, and the entry synced ahead of its content — so it is rewritten from the copy in hand,
/// which makes it readable here, and stamped with nothing: that instance stamped it when it
/// took it in, and its receipt arrives the same way the entry did. Reading it as an error
/// instead would stop every pass at that record for as long as the instance holding the
/// bytes stayed away.
pub(crate) async fn hold(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    collection: &str,
    rkey: &str,
    bytes: Vec<u8>,
    receipt: Option<&Receipt>,
) -> Result<bool, String> {
    let held = held_at(doc, blobs, author_id, collection, rkey).await?;
    if matches!(&held, Held::Bytes(b) if *b == bytes) {
        return Ok(false);
    }
    if let (Held::Absent, Some(receipt)) = (&held, receipt) {
        let key = pin_derive::receipt_rkey(collection, rkey);
        let stamped = held_at(doc, blobs, author_id, pin_derive::RECEIPT_COLLECTION, &key).await?;
        if matches!(stamped, Held::Absent) {
            let value = serde_json::to_vec(receipt).map_err(|e| format!("encode receipt: {e}"))?;
            crate::write_record(doc, author_id, pin_derive::RECEIPT_COLLECTION, &key, value)
                .await?;
        }
    }
    crate::write_record(doc, author_id, collection, rkey, bytes).await?;
    Ok(true)
}

/// What the doc holds at one key.
pub(crate) enum Held {
    Absent,
    Bytes(Vec<u8>),
    /// An entry whose content is not in the local store yet.
    Pending,
}

/// What the doc holds at `rkey` in `collection`, telling an entry whose bytes have not
/// arrived apart from one that is not there at all.
///
/// `read_record` answers both with an error, which is right for every caller that only
/// wants the bytes; here the difference decides whether a receipt is written. An error
/// from the doc itself is still an error — a store that will not answer is the one thing
/// left that stops a pass, and nothing outside this machine can cause it.
pub(crate) async fn held_at(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    collection: &str,
    rkey: &str,
) -> Result<Held, String> {
    #[cfg(test)]
    crate::reads::count();

    let entry = doc
        .get_exact(author_id, pin_derive::record_key(collection, rkey), false)
        .await
        .map_err(|e| format!("get {collection}/{rkey}: {e}"))?;
    let Some(entry) = entry else {
        return Ok(Held::Absent);
    };
    Ok(match blobs.get_bytes(entry.content_hash()).await {
        Ok(bytes) => Held::Bytes(bytes.to_vec()),
        Err(_) => Held::Pending,
    })
}

/// Let go of the record at `rkey` in `collection`, and its receipt.
///
/// The record first: removing the receipt first and then failing would leave a record held
/// with no receipt. The receipt's own removal failing is not reported, because the record
/// IS gone and the caller's account of what it withdrew should say so; what it costs is a
/// receipt left standing, so that the same record returning later counts as already seen.
pub(crate) async fn release(
    doc: &Doc,
    author_id: AuthorId,
    collection: &str,
    rkey: &str,
) -> Result<(), String> {
    crate::delete_record(doc, author_id, collection, rkey).await?;
    let _ = crate::delete_record(
        doc,
        author_id,
        pin_derive::RECEIPT_COLLECTION,
        &pin_derive::receipt_rkey(collection, rkey),
    )
    .await;
    Ok(())
}

/// The receipt for the record at `rkey` in `collection`, if one is held.
#[cfg(test)]
pub(crate) async fn receipt_of(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    collection: &str,
    rkey: &str,
) -> Option<Receipt> {
    let bytes = crate::read_record(
        doc,
        blobs,
        author_id,
        pin_derive::RECEIPT_COLLECTION,
        &pin_derive::receipt_rkey(collection, rkey),
    )
    .await
    .ok()??;
    serde_json::from_slice(&bytes).ok()
}
