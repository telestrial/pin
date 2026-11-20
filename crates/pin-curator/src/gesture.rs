//! A gesture of this identity's own — a like, a pin, a repost — made and withdrawn as one
//! command, seen through rather than left for loops to notice.
//!
//! Making one writes the signed record into `endorse/`, which is the first durable step and
//! the one another instance of this identity can finish from, then ASKS the three loops whose
//! work it is to run now: delivery, which knocks the record to whoever it is about, the
//! identity publisher, which puts it in the directory the graph crawls, and the engagement
//! pass, which folds it when the subject is this identity's own. Withdrawing deletes the
//! record and asks the same three: delivery knocks the withdrawal, the directory drops it,
//! the fold counts it out.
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
    engagement: (async_channel::Sender<()>, async_channel::Receiver<()>),
    pull: (async_channel::Sender<()>, async_channel::Receiver<()>),
    pending: (async_channel::Sender<()>, async_channel::Receiver<()>),
    queue: crate::queue::ResolutionQueue,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            identity: async_channel::bounded(1),
            deliver: async_channel::bounded(1),
            engagement: async_channel::bounded(1),
            pull: async_channel::bounded(1),
            pending: async_channel::bounded(1),
            queue: Default::default(),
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

    /// Ask the engagement loop for a pass now, which folds and reads anybody newly followed
    /// without crawling the graph.
    pub fn engage(&self) {
        let _ = self.engagement.0.try_send(());
    }

    /// Ask the pull loop for a pass now, which climbs every membership to its channel's key
    /// before it reads anything.
    pub fn climb(&self) {
        let _ = self.pull.0.try_send(());
    }

    /// Ask for somebody to be read and recorded in the crawl's index, as soon as `priority`
    /// says. Returns at once; the reader beside the discovery loop does the reading.
    pub fn resolve(&self, did: &str, priority: crate::Priority) {
        self.queue.add(did, priority);
    }

    /// The queue `resolve` puts people on.
    pub(crate) fn queue(&self) -> crate::queue::ResolutionQueue {
        self.queue.clone()
    }

    /// What the identity loop waits on.
    pub fn identity_asked(&self) -> Asked {
        Asked(self.identity.1.clone())
    }

    /// What the delivery loop waits on.
    pub fn deliver_asked(&self) -> Asked {
        Asked(self.deliver.1.clone())
    }

    /// What the engagement loop waits on.
    pub fn engagement_asked(&self) -> Asked {
        Asked(self.engagement.1.clone())
    }

    /// What the pull loop waits on.
    pub fn pull_asked(&self) -> Asked {
        Asked(self.pull.1.clone())
    }

    /// Ask the pending loop to look for commands to finish now: one was just accepted.
    pub fn finish_pending(&self) {
        let _ = self.pending.0.try_send(());
    }

    /// What the pending loop waits on.
    pub fn pending_asked(&self) -> Asked {
        Asked(self.pending.1.clone())
    }

    /// Whether the pull loop was asked since this was last called, taking the ask.
    #[cfg(test)]
    pub(crate) fn climb_taken(&self) -> bool {
        self.pull.1.try_recv().is_ok()
    }

    /// Which loops were asked since this was last called, as `(identity, deliver,
    /// engagement)`, taking the asks so the next call reports afresh.
    #[cfg(test)]
    pub(crate) fn taken(&self) -> (bool, bool, bool) {
        (
            self.identity.1.try_recv().is_ok(),
            self.deliver.1.try_recv().is_ok(),
            self.engagement.1.try_recv().is_ok(),
        )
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
    ctx.asks.engage();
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
    ctx.asks.engage();
    Ok(())
}

/// A comment as the frontend hands it over: what it is on, what it says, and the three things
/// only the screen knows — whose channel the post is on, whether its channel is public (the
/// reference), and whether the comment has to be sealed under a channel's key.
pub struct CommentDraft {
    /// What it is on: a post, or a comment it replies to.
    pub target: Endorsed,
    /// The post it sits under, a reply included: `(channelID, publishedAt)`.
    pub post: (String, String),
    pub version: String,
    /// The channel author's did:dht, on a public post only. Never on a reply.
    pub reference: Option<String>,
    /// Whose channel the post is on, at any visibility; absent when the screen did not know.
    pub post_author: Option<String>,
    pub body: String,
    pub attachments: Vec<pin_engagement::CommentAttachment>,
    pub facets: Vec<pin_engagement::Facet>,
    /// The channel whose key it is sealed under, when its channel is not public.
    pub seal_channel: Option<String>,
    /// Sia objects this comment uploaded for its files, to give back when it is withdrawn.
    /// Only what it minted: a file referenced from the library keeps its own reason to exist.
    pub minted: Vec<String>,
    /// The Sia object its words were uploaded as before the record, the way a post's are:
    /// `(id, url)`. Absent, the identity pass mints one afterwards (`comments::mint_bodies`).
    pub body_object: Option<(String, String)>,
}

/// A comment as the frontend names it, in one parser for both platforms.
pub fn comment_draft_from_json(json: &str) -> Result<CommentDraft, String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Draft {
        item: serde_json::Value,
        #[serde(default)]
        reference: Option<String>,
        #[serde(default)]
        post_author: Option<String>,
        body: String,
        #[serde(default)]
        attachments: Vec<pin_engagement::CommentAttachment>,
        #[serde(default)]
        facets: Vec<pin_engagement::Facet>,
        #[serde(default)]
        seal_channel: Option<String>,
        #[serde(default)]
        minted: Vec<String>,
        #[serde(default)]
        body_object: Option<BodyObjectRef>,
    }
    #[derive(serde::Deserialize)]
    struct BodyObjectRef {
        id: String,
        url: String,
    }
    let draft: Draft = serde_json::from_str(json).map_err(|e| format!("comment: {e}"))?;
    let (target, version) = item_from_json(&draft.item.to_string())?;
    let post = (
        draft.item["channelID"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        draft.item["publishedAt"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    );
    Ok(CommentDraft {
        target,
        post,
        version,
        reference: draft.reference,
        post_author: draft.post_author.filter(|a| !a.is_empty()),
        body: draft.body,
        attachments: draft.attachments,
        facets: draft.facets,
        seal_channel: draft.seal_channel,
        minted: draft.minted,
        body_object: draft.body_object.map(|b| (b.id, b.url)),
    })
}

/// One record a command writes, in the order given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub collection: &'static str,
    pub rkey: String,
    pub bytes: Vec<u8>,
}

/// What writing a comment writes, in order, and its id.
///
/// THE ORDER IS THE POINT. The seal mark goes before the record it classifies: a failure in
/// between leaves a mark with no comment, which is inert, where the other way leaves a comment
/// nothing says to seal, and one published in the clear cannot be taken back. The files mark
/// goes before the record too, so a record that then fails to write leaves its uploaded bytes
/// named by a mark, which is what the reclaim sweep collects. The record last.
///
/// A fresh record every time, unlike a gesture: saying something twice is two things said.
/// Signed here and checked before it is written, `verify` being what applies the body limit,
/// so a record the receiver would refuse is refused before anything lands.
pub fn comment_writes(
    app_key: &[u8; 32],
    draft: &CommentDraft,
    now: &str,
) -> Result<(String, Vec<Write>), String> {
    let seed = pin_derive::did_dht_seed(app_key);
    // Every comment names the post it sits under, a reply included, so whoever it reaches can
    // go to where it was said.
    let post = draft
        .post_author
        .as_ref()
        .map(|author| pin_engagement::SubjectRef {
            did_dht: author.clone(),
            channel_id: draft.post.0.clone(),
            published_at: Some(draft.post.1.clone()),
            attachment: None,
        });
    // A reply carries no reference at any tier: a `SubjectRef` describes a post, and a
    // comment's subject is derived from neither an author nor a channel.
    let reference = match (&draft.target, &draft.reference) {
        (
            Endorsed::Post {
                channel_id,
                published_at,
                attachment,
            },
            Some(did_dht),
        ) => Some(pin_engagement::SubjectRef {
            did_dht: did_dht.clone(),
            channel_id: channel_id.clone(),
            published_at: Some(published_at.clone()),
            attachment: attachment.clone(),
        }),
        _ => None,
    };
    let subject = draft.target.subject();
    let record = match post {
        Some(post) => pin_engagement::Endorsement::sign_comment_under(
            &seed,
            post,
            &subject,
            &draft.version,
            now,
            reference,
            &draft.body,
            draft.attachments.clone(),
            draft.facets.clone(),
        ),
        None => pin_engagement::Endorsement::sign_comment(
            &seed,
            &subject,
            &draft.version,
            now,
            reference,
            &draft.body,
            draft.attachments.clone(),
            draft.facets.clone(),
        ),
    }?;
    record.verify()?;
    let mut record = record;
    let id = record.comment_id();
    let rkey = pin_derive::comment_rkey(&record.subject, &id);
    // The words' own object, uploaded first as a post's are. Its URL sits outside the
    // signature, which is what lets it be named here or minted later alike.
    let body_object = draft
        .body_object
        .as_ref()
        .filter(|_| !draft.body.is_empty());
    if let Some((_, url)) = body_object {
        record.body_url = Some(url.clone());
    }

    let mut writes = Vec::new();
    if let Some(channel) = &draft.seal_channel {
        writes.push(Write {
            collection: pin_derive::COMMENT_SEAL_COLLECTION,
            rkey: rkey.clone(),
            bytes: serde_json::to_vec(&serde_json::json!({ "channelID": channel }))
                .map_err(|e| format!("encode seal mark: {e}"))?,
        });
    }
    // The body's reclaim mark before the record, as the files mark: a record that then fails
    // to write leaves the uploaded words named by a mark, which is what the reclaim collects.
    if let Some((object_id, _)) = body_object {
        writes.push(Write {
            collection: pin_derive::COMMENT_OBJECT_COLLECTION,
            rkey: rkey.clone(),
            bytes: serde_json::to_vec(&serde_json::json!({ "id": object_id }))
                .map_err(|e| format!("encode body mark: {e}"))?,
        });
    }
    if !draft.minted.is_empty() {
        writes.push(Write {
            collection: pin_derive::COMMENT_FILES_COLLECTION,
            rkey: rkey.clone(),
            bytes: serde_json::to_vec(&serde_json::json!({ "ids": draft.minted }))
                .map_err(|e| format!("encode files mark: {e}"))?,
        });
    }
    writes.push(Write {
        collection: pin_derive::COMMENT_COLLECTION,
        rkey,
        bytes: serde_json::to_vec(&record).map_err(|e| format!("encode comment: {e}"))?,
    });
    Ok((id, writes))
}

/// Write a comment: its marks and its record, in `comment_writes`' order, then ask delivery
/// and the directory to run now. Answers its id.
pub async fn comment(
    ctx: &GestureContext,
    draft: &CommentDraft,
    now: &str,
) -> Result<String, String> {
    let (id, writes) = comment_writes(&ctx.app_key, draft, now)?;
    for w in writes {
        write_record(&ctx.doc, ctx.author_id, w.collection, &w.rkey, w.bytes).await?;
    }
    ctx.asks.deliver();
    ctx.asks.publish_directory();
    ctx.asks.engage();
    Ok(id)
}

/// What taking a comment back deletes, in order: the record — that being the withdrawal —
/// then its seal mark, which classifies nothing once the record is gone.
///
/// Its FILES mark is left: once the record is gone it is the only thing that still knows
/// which objects to give back, and the reclaim sweep deletes it after the bytes.
pub fn comment_withdrawal(target: &Endorsed, comment_id: &str) -> Vec<(&'static str, String)> {
    let rkey = pin_derive::comment_rkey(&target.subject(), comment_id);
    vec![
        (pin_derive::COMMENT_COLLECTION, rkey.clone()),
        (pin_derive::COMMENT_SEAL_COLLECTION, rkey),
    ]
}

/// Take a comment back, then ask delivery to tell whoever it reached and the directory to
/// drop it. Not holding it is not an error.
pub async fn withdraw_comment(
    ctx: &GestureContext,
    target: &Endorsed,
    comment_id: &str,
) -> Result<(), String> {
    for (collection, rkey) in comment_withdrawal(target, comment_id) {
        delete_record(&ctx.doc, ctx.author_id, collection, &rkey).await?;
    }
    ctx.asks.deliver();
    ctx.asks.publish_directory();
    ctx.asks.engage();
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

    /// A like is signed by this identity, verifies, and asks its three loops to run.
    #[tokio::test]
    async fn a_like_is_written_signed_and_asks_its_loops() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = ctx(&me);
        let (identity, deliver) = (ctx.asks.identity_asked(), ctx.asks.deliver_asked());
        let engagement = ctx.asks.engagement_asked();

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
        assert_eq!(engagement.0.len(), 1, "and the fold");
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

    fn draft(json: serde_json::Value) -> CommentDraft {
        comment_draft_from_json(&json.to_string()).expect("draft")
    }

    /// A sealed comment that minted files writes its seal mark, then its files mark, then
    /// the record — the order that never leaves a comment unclassified or bytes unnamed.
    #[test]
    fn a_comment_writes_its_marks_before_its_record() {
        let app_key = [7u8; 32];
        let d = draft(serde_json::json!({
            "item": { "channelID": "chan", "publishedAt": "2026-10-18T00:00:00.000Z" },
            "postAuthor": "did:dht:author",
            "body": "a remark",
            "sealChannel": "chan",
            "minted": ["obj1"],
        }));
        let (id, writes) = comment_writes(&app_key, &d, "2026-10-18T00:00:01.000Z").unwrap();
        let order: Vec<&str> = writes.iter().map(|w| w.collection).collect();
        assert_eq!(
            order,
            vec![
                pin_derive::COMMENT_SEAL_COLLECTION,
                pin_derive::COMMENT_FILES_COLLECTION,
                pin_derive::COMMENT_COLLECTION,
            ]
        );
        let record: pin_engagement::Endorsement = serde_json::from_slice(&writes[2].bytes).unwrap();
        assert!(record.verify().is_ok());
        assert_eq!(record.comment_id(), id);
        assert_eq!(
            writes[2].rkey,
            pin_derive::comment_rkey(&record.subject, &id)
        );
        assert!(
            writes.iter().all(|w| w.rkey == writes[2].rkey),
            "one address for all three"
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&writes[0].bytes).unwrap(),
            serde_json::json!({ "channelID": "chan" })
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&writes[1].bytes).unwrap(),
            serde_json::json!({ "ids": ["obj1"] })
        );
        assert_eq!(
            record.post.as_ref().map(|p| p.did_dht.as_str()),
            Some("did:dht:author"),
            "it names the post it sits under"
        );
    }

    /// Words uploaded first, as a post's are: the body's reclaim mark before the record, and
    /// the record naming the object, its signature untouched by the URL.
    #[test]
    fn a_comment_uploaded_first_names_its_words_object() {
        let d = draft(serde_json::json!({
            "item": { "channelID": "chan", "publishedAt": "t" },
            "reference": "did:dht:author",
            "body": "a remark",
            "bodyObject": { "id": "body1", "url": "sia://body1#encryption_key=k" },
        }));
        let (_, writes) = comment_writes(&[7u8; 32], &d, "2026-10-18T00:00:01.000Z").unwrap();
        let order: Vec<&str> = writes.iter().map(|w| w.collection).collect();
        assert_eq!(
            order,
            vec![
                pin_derive::COMMENT_OBJECT_COLLECTION,
                pin_derive::COMMENT_COLLECTION,
            ]
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&writes[0].bytes).unwrap(),
            serde_json::json!({ "id": "body1" })
        );
        let record: pin_engagement::Endorsement = serde_json::from_slice(&writes[1].bytes).unwrap();
        assert_eq!(
            record.body_url.as_deref(),
            Some("sia://body1#encryption_key=k")
        );
        assert!(record.verify().is_ok(), "the URL is outside the signature");
        assert!(
            !crate::comments::needs_minting(&record),
            "the identity pass leaves it alone"
        );
    }

    /// A public comment with nothing uploaded is the record alone.
    #[test]
    fn a_plain_comment_is_its_record_alone() {
        let d = draft(serde_json::json!({
            "item": { "channelID": "chan", "publishedAt": "t" },
            "reference": "did:dht:author",
            "body": "hello",
        }));
        let (_, writes) = comment_writes(&[7u8; 32], &d, "2026-10-18T00:00:01.000Z").unwrap();
        assert_eq!(writes.len(), 1);
        let record: pin_engagement::Endorsement = serde_json::from_slice(&writes[0].bytes).unwrap();
        assert_eq!(
            record.reference.as_ref().map(|r| r.did_dht.as_str()),
            Some("did:dht:author"),
            "a public post's comment carries the reference"
        );
    }

    /// A reply names its parent comment as its subject and carries no reference, whatever
    /// the screen passed.
    #[test]
    fn a_reply_is_on_its_parent_and_carries_no_reference() {
        let d = draft(serde_json::json!({
            "item": {
                "channelID": "chan",
                "publishedAt": "t",
                "comment": { "actor": "did:dht:parent", "createdAt": "u" },
            },
            "reference": "did:dht:author",
            "body": "a reply",
        }));
        let (_, writes) = comment_writes(&[7u8; 32], &d, "2026-10-18T00:00:01.000Z").unwrap();
        let record: pin_engagement::Endorsement = serde_json::from_slice(&writes[0].bytes).unwrap();
        assert_eq!(
            record.subject,
            pin_crypto::comment_subject("did:dht:parent", "u")
        );
        assert!(record.reference.is_none());
        assert!(record.verify().is_ok());
    }

    /// A body past the limit is refused before anything is written.
    #[test]
    fn an_oversized_comment_is_refused_before_it_is_written() {
        let d = draft(serde_json::json!({
            "item": { "channelID": "chan", "publishedAt": "t" },
            "body": "x".repeat(pin_engagement::MAX_BODY_BYTES + 1),
        }));
        assert!(comment_writes(&[7u8; 32], &d, "2026-10-18T00:00:01.000Z").is_err());
    }

    /// The command writes the plan and asks its loops; taking it back deletes the record
    /// and its seal mark and leaves the files mark for the reclaim sweep.
    #[tokio::test]
    async fn a_comment_is_written_and_taken_back_through_the_command() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let ctx = ctx(&me);
        let (identity, deliver) = (ctx.asks.identity_asked(), ctx.asks.deliver_asked());
        let engagement = ctx.asks.engagement_asked();
        let d = draft(serde_json::json!({
            "item": { "channelID": "chan", "publishedAt": "t" },
            "body": "a remark",
            "sealChannel": "chan",
            "minted": ["obj1"],
        }));
        let id = comment(&ctx, &d, "2026-10-18T00:00:01.000Z")
            .await
            .expect("comment");
        assert_eq!(
            (identity.0.len(), deliver.0.len(), engagement.0.len()),
            (1, 1, 1)
        );
        let rkey = pin_derive::comment_rkey(&d.target.subject(), &id);
        let held = |collection: &'static str| {
            let (me, rkey) = (&me, rkey.clone());
            async move {
                read_record(&me.doc, &me.blobs, me.author_id, collection, &rkey)
                    .await
                    .unwrap()
                    .is_some()
            }
        };
        assert!(held(pin_derive::COMMENT_COLLECTION).await);
        assert!(held(pin_derive::COMMENT_SEAL_COLLECTION).await);
        assert!(held(pin_derive::COMMENT_FILES_COLLECTION).await);

        let _ = (
            identity.0.try_recv(),
            deliver.0.try_recv(),
            engagement.0.try_recv(),
        );
        withdraw_comment(&ctx, &d.target, &id)
            .await
            .expect("withdraw");
        assert!(!held(pin_derive::COMMENT_COLLECTION).await);
        assert!(!held(pin_derive::COMMENT_SEAL_COLLECTION).await);
        assert!(
            held(pin_derive::COMMENT_FILES_COLLECTION).await,
            "the files mark outlives the record"
        );
        assert_eq!(
            (identity.0.len(), deliver.0.len(), engagement.0.len()),
            (1, 1, 1)
        );
    }

    /// Withdrawing deletes the record and asks its loops.
    #[tokio::test]
    async fn a_withdrawal_deletes_and_asks_its_loops() {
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
        let engagement = ctx.asks.engagement_asked();
        let _ = (
            identity.0.try_recv(),
            deliver.0.try_recv(),
            engagement.0.try_recv(),
        );

        withdraw(&ctx, "like", &post()).await.expect("withdraw");
        assert!(held(&me, "like").await.is_none());
        assert_eq!(
            (identity.0.len(), deliver.0.len(), engagement.0.len()),
            (1, 1, 1)
        );
    }
}
