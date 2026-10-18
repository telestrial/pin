//! A gesture of this identity's own — a like, a pin, a repost — made and withdrawn as one
//! command, seen through rather than left for loops to notice.
//!
//! Making one writes the signed record into `endorse/`, which is the first durable step and
//! the one another instance of this identity can finish from, then ASKS the two loops whose
//! work it is to run now: delivery, which knocks the record to whoever it is about, and the
//! identity publisher, which puts it in the directory the graph crawls. Withdrawing deletes
//! the record and asks the same two: delivery knocks the withdrawal, the directory drops it.
//!
//! What is left after a crash is readable from the doc, so nothing here needs remembering: a
//! record with no delivery mark is undelivered, a withdrawn one with a mark still standing
//! has its withdrawal unsent, and a directory whose fingerprint has moved is unpublished. The
//! loops' first passes on a start, and their cadences, finish all three.

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};

use crate::{delete_record, read_record, write_record};

/// The loops a command asks to run now. A one-slot channel each, so asking while a run is
/// already owed coalesces into it.
#[derive(Clone)]
pub struct Asks {
    identity: (async_channel::Sender<()>, async_channel::Receiver<()>),
    deliver: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            identity: async_channel::bounded(1),
            deliver: async_channel::bounded(1),
        }
    }
}

/// What a loop waits on to be asked.
#[derive(Clone)]
pub struct Asked(async_channel::Receiver<()>);

impl Asked {
    /// Until asked. Never returns once nothing can ask, so a loop racing it against its
    /// cadence degrades to the cadence rather than spinning.
    pub(crate) async fn wait(&self) {
        if self.0.recv().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Asks {
    /// Ask the identity publisher to assemble and publish the directory now.
    pub fn publish_directory(&self) {
        let _ = self.identity.0.try_send(());
    }

    /// Ask delivery to knock what is outstanding now.
    pub fn deliver(&self) {
        let _ = self.deliver.0.try_send(());
    }

    /// What the identity loop waits on.
    pub fn identity_asked(&self) -> Asked {
        Asked(self.identity.1.clone())
    }

    /// What the delivery loop waits on.
    pub fn deliver_asked(&self) -> Asked {
        Asked(self.deliver.1.clone())
    }
}

/// What a gesture is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endorsed {
    /// A post, or one file of it named by its content hash.
    Post {
        channel_id: String,
        published_at: String,
        attachment: Option<String>,
    },
    /// A comment, by its intrinsic address.
    Comment { actor: String, created_at: String },
}

impl Endorsed {
    /// The subject the record names.
    pub fn subject(&self) -> String {
        match self {
            Endorsed::Post {
                channel_id,
                published_at,
                attachment: Some(hash),
            } => pin_crypto::attachment_subject(channel_id, published_at, hash),
            Endorsed::Post {
                channel_id,
                published_at,
                attachment: None,
            } => pin_crypto::engagement_subject(channel_id, published_at),
            Endorsed::Comment { actor, created_at } => {
                pin_crypto::comment_subject(actor, created_at)
            }
        }
    }
}

/// An item as the frontend names one — its `EndorsedItem` — and the version a gesture on it
/// carries, which is the item's content hash or empty.
///
/// One parser for both platforms, so the field names are spelled once: `channelID` and
/// `publishedAt` are exactly the casing serde's own renaming would get wrong.
pub fn item_from_json(json: &str) -> Result<(Endorsed, String), String> {
    #[derive(serde::Deserialize)]
    struct Comment {
        actor: String,
        #[serde(rename = "createdAt")]
        created_at: String,
    }
    #[derive(serde::Deserialize)]
    struct Item {
        #[serde(rename = "channelID")]
        channel_id: String,
        #[serde(rename = "publishedAt")]
        published_at: String,
        #[serde(rename = "contentHash", default)]
        content_hash: Option<String>,
        #[serde(default)]
        comment: Option<Comment>,
        #[serde(default)]
        attachment: Option<String>,
    }
    let item: Item = serde_json::from_str(json).map_err(|e| format!("gesture item: {e}"))?;
    let target = match item.comment {
        Some(c) => Endorsed::Comment {
            actor: c.actor,
            created_at: c.created_at,
        },
        None => Endorsed::Post {
            channel_id: item.channel_id,
            published_at: item.published_at,
            attachment: item.attachment,
        },
    };
    Ok((target, item.content_hash.unwrap_or_default()))
}

/// Everything a gesture command needs.
pub struct GestureContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    pub app_key: [u8; 32],
    pub asks: Asks,
}

/// Make a gesture: sign the record, write it, and ask delivery and the directory to run.
/// Answers whether anything was written.
///
/// Nothing is written when the record held already says the same — the same version, the
/// same reference author, and the same file when there is a reference — so repeating a
/// gesture neither churns the doc nor asks anything. A record that will not parse reads as
/// absent and is rewritten.
///
/// A RECORD KEEPS THE MOMENT IT WAS MADE: a rewrite reuses the held `createdAt`. A rewrite
/// that only changes the reference then produces the identical signature, the reference
/// being outside the signed bytes, and a withdrawal's recency guard — honoured only when
/// newer than what it withdraws — cannot be outrun by an endorsement restamped on each
/// rewrite.
///
/// `reference` is the author's did:dht, given only for a public subject: it makes the
/// record navigable, which on anything else would give the channel away. A comment never
/// carries one.
pub async fn endorse(
    ctx: &GestureContext,
    kind: &str,
    target: &Endorsed,
    version: &str,
    reference: Option<&str>,
    now: &str,
) -> Result<bool, String> {
    let rkey = endorse_rkey(kind, target);
    let held: Option<serde_json::Value> = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &rkey,
    )
    .await?
    .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let Some(record) = record_for(
        &ctx.app_key,
        kind,
        target,
        version,
        reference,
        held.as_ref(),
        now,
    )?
    else {
        return Ok(false);
    };
    let bytes = serde_json::to_vec(&record).map_err(|e| format!("encode endorsement: {e}"))?;
    write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &rkey,
        bytes,
    )
    .await?;
    ctx.asks.deliver();
    ctx.asks.publish_directory();
    Ok(true)
}

/// Where a gesture's record lives in `endorse/`.
pub fn endorse_rkey(kind: &str, target: &Endorsed) -> String {
    pin_derive::endorse_rkey(kind, &target.subject())
}

/// The record a gesture writes, given what is held there now, or `None` when the held one
/// already says the same. The rules `endorse` applies, apart from any doc, so the
/// integration tier's stand-in for the doc applies these and no copy of them.
pub fn record_for(
    app_key: &[u8; 32],
    kind: &str,
    target: &Endorsed,
    version: &str,
    reference: Option<&str>,
    held: Option<&serde_json::Value>,
    now: &str,
) -> Result<Option<pin_engagement::Endorsement>, String> {
    let attachment = match target {
        Endorsed::Post { attachment, .. } => attachment.as_deref(),
        Endorsed::Comment { .. } => None,
    };
    let reference = match target {
        Endorsed::Comment { .. } => None,
        Endorsed::Post { .. } => reference,
    };
    if let Some(held) = held {
        if !differs(held, version, reference, attachment) {
            return Ok(None);
        }
    }
    let made_at = held
        .and_then(|h| h["createdAt"].as_str())
        .unwrap_or(now)
        .to_string();
    let subject_ref = match (target, reference) {
        (
            Endorsed::Post {
                channel_id,
                published_at,
                attachment,
            },
            Some(did_dht),
        ) => Some(pin_engagement::SubjectRef {
            did_dht: did_dht.to_string(),
            channel_id: channel_id.clone(),
            published_at: Some(published_at.clone()),
            attachment: attachment.clone(),
        }),
        _ => None,
    };
    pin_engagement::Endorsement::sign(
        &pin_derive::did_dht_seed(app_key),
        kind,
        &target.subject(),
        version,
        &made_at,
        subject_ref,
    )
    .map(Some)
}

/// Withdraw a gesture: delete the record, and ask delivery to knock the withdrawal and the
/// directory to drop it. Deleting what is not held is not an error.
pub async fn withdraw(ctx: &GestureContext, kind: &str, target: &Endorsed) -> Result<(), String> {
    let rkey = endorse_rkey(kind, target);
    delete_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        &rkey,
    )
    .await?;
    ctx.asks.deliver();
    ctx.asks.publish_directory();
    Ok(())
}

/// Whether a held record disagrees with what would be written now.
///
/// The attachment is compared only when there IS a reference to carry it: a hash-only
/// attachment endorsement has none, and comparing unconditionally would report a difference
/// forever and rewrite the record on every repeat.
fn differs(
    held: &serde_json::Value,
    version: &str,
    reference: Option<&str>,
    attachment: Option<&str>,
) -> bool {
    if held["version"].as_str() != Some(version) {
        return true;
    }
    if held["ref"]["didDht"].as_str() != reference {
        return true;
    }
    reference.is_some() && held["ref"]["attachment"].as_str() != attachment
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    fn ctx(me: &Identity) -> GestureContext {
        GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: Asks::default(),
        }
    }

    fn post() -> Endorsed {
        Endorsed::Post {
            channel_id: "chan".into(),
            published_at: "2026-10-18T00:00:00.000Z".into(),
            attachment: None,
        }
    }

    async fn held(me: &Identity, kind: &str) -> Option<pin_engagement::Endorsement> {
        read_record(
            &me.doc,
            &me.blobs,
            me.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(kind, &post().subject()),
        )
        .await
        .unwrap()
        .map(|b| serde_json::from_slice(&b).unwrap())
    }

    /// A like is signed by this identity, verifies, and asks both loops to run.
    #[tokio::test]
    async fn a_like_is_written_signed_and_asks_both_loops() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = ctx(&me);
        let (identity, deliver) = (ctx.asks.identity_asked(), ctx.asks.deliver_asked());

        let wrote = endorse(
            &ctx,
            "like",
            &post(),
            "v1",
            Some(&me.did),
            "2026-10-18T00:00:01.000Z",
        )
        .await
        .expect("endorse");
        assert!(wrote);
        let record = held(&me, "like").await.expect("held");
        assert!(record.verify().is_ok());
        assert_eq!(record.actor, me.did);
        assert_eq!(record.subject, post().subject());
        assert_eq!(identity.0.len(), 1, "the directory is asked for");
        assert_eq!(deliver.0.len(), 1, "and delivery");
    }

    /// Repeating a gesture writes nothing and asks nothing; a rewrite keeps when it was made.
    #[tokio::test]
    async fn a_repeat_writes_nothing_and_a_rewrite_keeps_its_moment() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = ctx(&me);
        let deliver = ctx.asks.deliver_asked();
        endorse(
            &ctx,
            "like",
            &post(),
            "v1",
            None,
            "2026-10-18T00:00:01.000Z",
        )
        .await
        .unwrap();
        let _ = deliver.0.try_recv();

        let again = endorse(
            &ctx,
            "like",
            &post(),
            "v1",
            None,
            "2026-10-18T00:00:09.000Z",
        )
        .await
        .unwrap();
        assert!(!again, "the same gesture again writes nothing");
        assert_eq!(deliver.0.len(), 0, "and asks nothing");

        let edited = endorse(
            &ctx,
            "like",
            &post(),
            "v2",
            None,
            "2026-10-18T00:00:09.000Z",
        )
        .await
        .unwrap();
        assert!(edited, "a new version rewrites");
        let record = held(&me, "like").await.unwrap();
        assert_eq!(record.version, "v2");
        assert_eq!(
            record.created_at, "2026-10-18T00:00:01.000Z",
            "made when it was made"
        );
    }

    /// The frontend's own names for an item's fields, a post's and a comment's.
    #[test]
    fn an_item_reads_as_the_frontend_names_it() {
        let (post, version) = item_from_json(
            r#"{"channelID":"c","publishedAt":"t","contentHash":"h","attachment":"a"}"#,
        )
        .unwrap();
        assert_eq!(
            post,
            Endorsed::Post {
                channel_id: "c".into(),
                published_at: "t".into(),
                attachment: Some("a".into()),
            }
        );
        assert_eq!(version, "h");
        let (comment, version) = item_from_json(
            r#"{"channelID":"c","publishedAt":"t","comment":{"actor":"did:dht:x","createdAt":"u"}}"#,
        )
        .unwrap();
        assert_eq!(
            comment,
            Endorsed::Comment {
                actor: "did:dht:x".into(),
                created_at: "u".into(),
            }
        );
        assert_eq!(version, "", "no content hash is an empty version");
        assert!(item_from_json(r#"{"channelId":"c","publishedAt":"t"}"#).is_err());
    }

    /// Withdrawing deletes the record and asks both loops.
    #[tokio::test]
    async fn a_withdrawal_deletes_and_asks_both_loops() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = ctx(&me);
        endorse(
            &ctx,
            "like",
            &post(),
            "v1",
            None,
            "2026-10-18T00:00:01.000Z",
        )
        .await
        .unwrap();
        let (identity, deliver) = (ctx.asks.identity_asked(), ctx.asks.deliver_asked());
        let _ = (identity.0.try_recv(), deliver.0.try_recv());

        withdraw(&ctx, "like", &post()).await.expect("withdraw");
        assert!(held(&me, "like").await.is_none());
        assert_eq!((identity.0.len(), deliver.0.len()), (1, 1));
    }
}
