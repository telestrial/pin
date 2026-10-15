//! What has happened to this identity, as the Activity page lists it.
//!
//! Derived on every read from what the doc already holds — the two engagement logs, their
//! receipts, and the seen marks — and never stored, so a gesture withdrawn before anyone
//! looked simply is not there, and no count can drift from the records behind it.
//!
//! What counts is anything addressed to this identity or made on something it wrote:
//! follows of it or its channels, likes, pins, reposts and comments on its posts and on its
//! own comments, and comments anywhere whose words mention it. The logs hold more than that,
//! because a host registers every comment under its posts as a subject and folds what others
//! do to them — so a record on somebody ELSE's comment is held here and left out of this
//! list unless it mentions this identity. A reply notifies its immediate parent's author
//! only, and a post's author is told of the comments on the post itself.
//!
//! So is a POST that names it, in a channel it reads — held by `mentions` from the cached
//! manifests, with the post's coordinates and no signed record of its own.
//!
//! A comment that names this identity somewhere other than on its own post or comment is
//! listed as a `mention`. One on your own post or comment stays a `comment`, being to you
//! already. Which is which is read off the receipt, which this page reads anyway.
//! This identity's own records are left out too, and need no test for it: only a record
//! somebody else made is ever given a receipt.
//!
//! Whether an item is unread is asked of its receipt's instance alone (`seen`). An item with
//! no receipt was held before receipts existed, and counts as read — the receipt is written
//! before its record, so nothing taken in since can be without one, and treating that
//! history as new would bury the first look at the page. An item whose receipt has not
//! finished syncing counts as unread, being the direction that shows too much.

use std::collections::{BTreeMap, HashSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use pin_engagement::{Endorsement, SubjectRef};
use serde::{Deserialize, Serialize};

use crate::receipts::{held_at, Held, Receipt};

/// One thing that happened.
///
/// Read back as well as written: the page hands the items it showed to `mark_shown`, so
/// a mark moves to what was on screen.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ActivityItem {
    /// `like`, `pin`, `repost`, `follow`, `comment` or `mention`.
    pub kind: String,
    /// Who did it.
    pub actor: String,
    /// What it was done to: a post's subject, a channelID, this identity's did, or the id of
    /// a comment this identity wrote.
    pub subject: String,
    /// When it was first held, by the receiving instance's clock. Absent for an item held
    /// before receipts existed, and for one whose receipt has not synced yet.
    #[serde(
        default,
        rename = "receivedAt",
        skip_serializing_if = "Option::is_none"
    )]
    pub received_at: Option<String>,
    /// The instance that first held it, alongside `receivedAt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    pub unread: bool,
    /// The signed record, for what a row shows of it — a comment's words, a post's
    /// coordinates. Absent while its bytes have not arrived, and on a mention in a post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<Endorsement>,
    /// For a mention in a POST: where the post is. The post itself is the record, and it is
    /// in its channel's manifest rather than here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<SubjectRef>,
}

/// One page of the list, and the totals across all of it.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ActivityPage {
    pub items: Vec<ActivityItem>,
    /// Items in the whole list.
    pub total: usize,
    /// Unread items in the whole list — what the sidebar shows, and asked for with a limit
    /// of zero.
    pub unread: usize,
}

/// The kind a listed comment takes when its words mention this identity.
pub const MENTION: &str = "mention";

/// One held record, before it is read.
struct Entry {
    collection: &'static str,
    rkey: String,
    kind: String,
    actor: String,
    subject: String,
    /// Listed only if it mentions this identity: a reply under somebody else's comment.
    mention_only: bool,
}

/// The page of `limit` items starting at `offset`, newest first.
///
/// Newest by when each item was first held, falling back to when its actor says they made
/// it for an item with no receipt. Stamps from two instances share no clock, so this order
/// is approximate across devices — which is all a list needs, and why unread is never
/// decided by it.
///
/// Every held record's receipt is read to count the unread, so this costs one doc read per
/// item in the list — and per reply held under somebody else's comment, whose receipt is
/// what says whether it mentions this identity. Records themselves are read only for the page, and for items with no
/// readable receipt to order them by.
pub async fn activity_page(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    own_did: &str,
    offset: usize,
    limit: usize,
) -> Result<ActivityPage, String> {
    let moderation = crate::moderation::read_moderation(doc, blobs, author_id).await?;
    let entries = entries(doc, author_id, own_did, &moderation).await?;
    let seen = crate::seen::read_seen(doc, blobs, author_id).await?;

    struct Ranked {
        entry: Entry,
        receipt: Option<Receipt>,
        unread: bool,
        order: String,
        record: Option<Option<Endorsement>>,
    }
    let in_post = |entry: &Entry| entry.collection == pin_derive::MENTION_COLLECTION;
    let mut ranked = Vec::with_capacity(entries.len());
    for mut entry in entries {
        let key = pin_derive::receipt_rkey(entry.collection, &entry.rkey);
        let (receipt, unread) =
            match held_at(doc, blobs, author_id, pin_derive::RECEIPT_COLLECTION, &key).await? {
                Held::Bytes(bytes) => match serde_json::from_slice::<Receipt>(&bytes) {
                    Ok(r) => {
                        let unread = seen.get(&r.instance).is_none_or(|mark| r.at > *mark);
                        (Some(r), unread)
                    }
                    Err(_) => (None, true),
                },
                Held::Pending => (None, true),
                Held::Absent => (None, false),
            };
        let mention = receipt.as_ref().is_some_and(|r| r.mention);
        if entry.mention_only && !mention {
            continue;
        }
        if mention {
            entry.kind = MENTION.to_string();
        }
        let (order, record) = match &receipt {
            Some(r) => (r.at.clone(), None),
            // A mention in a post has no signed record here to order it by.
            None if in_post(&entry) => (String::new(), Some(None)),
            None => {
                let record = read(doc, blobs, author_id, &entry).await?;
                let order = record
                    .as_ref()
                    .map(|r| r.created_at.clone())
                    .unwrap_or_default();
                (order, Some(record))
            }
        };
        ranked.push(Ranked {
            entry,
            receipt,
            unread,
            order,
            record,
        });
    }
    ranked.sort_by(|a, b| {
        b.order
            .cmp(&a.order)
            .then_with(|| a.entry.rkey.cmp(&b.entry.rkey))
    });

    let total = ranked.len();
    let unread = ranked.iter().filter(|r| r.unread).count();
    let mut items = Vec::new();
    for r in ranked.into_iter().skip(offset).take(limit) {
        let post = if in_post(&r.entry) {
            match held_at(doc, blobs, author_id, r.entry.collection, &r.entry.rkey).await? {
                Held::Bytes(bytes) => serde_json::from_slice(&bytes).ok(),
                Held::Pending | Held::Absent => None,
            }
        } else {
            None
        };
        let record = match r.record {
            Some(record) => record,
            None => read(doc, blobs, author_id, &r.entry).await?,
        };
        items.push(ActivityItem {
            kind: r.entry.kind,
            actor: r.entry.actor,
            subject: r.entry.subject,
            received_at: r.receipt.as_ref().map(|x| x.at.clone()),
            instance: r.receipt.map(|x| x.instance),
            unread: r.unread,
            record,
            post,
        });
    }
    Ok(ActivityPage {
        items,
        total,
        unread,
    })
}

/// Every held record that may belong in the list, from the log keys alone.
///
/// A key already says whose record it is and what it is about, so the filtering costs two
/// scans and no reads: a comment's key names its author, which is what decides whether a
/// record on that comment is about this identity. A reply under somebody else's comment
/// can still mention this identity, which no key says, so it comes back marked to be
/// decided by its receipt.
/// Nothing from anybody muted or blocked, nor a mention in a post on a muted channel: the
/// list and its unread count are derived, so a mute lifted brings them straight back.
async fn entries(
    doc: &Doc,
    author_id: AuthorId,
    own_did: &str,
    moderation: &crate::moderation::Moderation,
) -> Result<Vec<Entry>, String> {
    let hidden = |actor: &str| {
        moderation.muted_people.contains(actor) || moderation.blocked.contains_key(actor)
    };
    let gestures = crate::list_rkeys(doc, author_id, pin_derive::ENGAGEMENT_LOG_COLLECTION).await?;
    let comments = crate::list_rkeys(doc, author_id, pin_derive::COMMENT_LOG_COLLECTION).await?;
    let in_posts = crate::list_rkeys(doc, author_id, pin_derive::MENTION_COLLECTION).await?;

    // The comments held here that somebody ELSE wrote. A record on one of those is about
    // them, however it came to be held. A comment's id is derived from its author, so no
    // id can belong to two people.
    let theirs: HashSet<&str> = comments
        .iter()
        .filter_map(|k| pin_derive::parse_comment_log_rkey(k))
        .filter(|(_, _, actor)| *actor != own_did)
        .map(|(_, id, _)| id)
        .collect();

    let mut out = Vec::new();
    for rkey in &gestures {
        let Some((subject, kind, actor)) = pin_derive::parse_engagement_log_rkey(rkey) else {
            continue;
        };
        if actor == own_did || theirs.contains(subject) || hidden(actor) {
            continue;
        }
        out.push(Entry {
            collection: pin_derive::ENGAGEMENT_LOG_COLLECTION,
            rkey: rkey.clone(),
            kind: kind.to_string(),
            actor: actor.to_string(),
            subject: subject.to_string(),
            mention_only: false,
        });
    }
    for rkey in &comments {
        let Some((subject, _, actor)) = pin_derive::parse_comment_log_rkey(rkey) else {
            continue;
        };
        if actor == own_did || hidden(actor) {
            continue;
        }
        out.push(Entry {
            collection: pin_derive::COMMENT_LOG_COLLECTION,
            rkey: rkey.clone(),
            kind: pin_engagement::KIND_COMMENT.to_string(),
            actor: actor.to_string(),
            subject: subject.to_string(),
            mention_only: theirs.contains(subject),
        });
    }
    for rkey in &in_posts {
        let Some((channel_id, subject, author)) = pin_derive::parse_mention_rkey(rkey) else {
            continue;
        };
        if hidden(author) || moderation.muted_channels.contains(channel_id) {
            continue;
        }
        out.push(Entry {
            collection: pin_derive::MENTION_COLLECTION,
            rkey: rkey.clone(),
            kind: MENTION.to_string(),
            actor: author.to_string(),
            subject: subject.to_string(),
            mention_only: false,
        });
    }
    Ok(out)
}

/// One held record, or `None` while its bytes have not arrived or if it will not parse.
async fn read(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    entry: &Entry,
) -> Result<Option<Endorsement>, String> {
    Ok(
        match held_at(doc, blobs, author_id, entry.collection, &entry.rkey).await? {
            Held::Bytes(bytes) => serde_json::from_slice(&bytes).ok(),
            Held::Pending | Held::Absent => None,
        },
    )
}

/// The receipts' instances and stamps as `seen::mark_seen` takes them, for the items shown:
/// each instance's newest stamp among them. What the page passes back when it is opened, so
/// a mark moves to what was on screen rather than to the time it was looked at.
pub fn marks_for(items: &[ActivityItem]) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for item in items {
        let (Some(instance), Some(at)) = (&item.instance, &item.received_at) else {
            continue;
        };
        let newest = out.entry(instance.clone()).or_default();
        if *at > *newest {
            *newest = at.clone();
        }
    }
    out
}

/// Move the seen marks to what `items_json` — a page's items, as `activity_page` gave
/// them — showed. Answers how many marks moved.
///
/// The items rather than a time, so that something which arrived while the page was open,
/// and so was never on screen, stays unread.
pub async fn mark_shown(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    items_json: &str,
) -> Result<usize, String> {
    let items: Vec<ActivityItem> =
        serde_json::from_str(items_json).map_err(|e| format!("parse items: {e}"))?;
    crate::seen::mark_seen(doc, blobs, author_id, &marks_for(&items)).await
}
