//! Fold what others have endorsed into the counts this identity publishes.
//!
//! This is the author's half of engagement, and the reason Pin needs no AppView. Nobody
//! writes into anybody else's repo: an engager records their endorsement in their own
//! directory, and the author reads it, verifies it, holds it, and publishes a tally over
//! what they hold. Firehose becomes a crawl; AppView becomes the person whose surface it
//! is.
//!
//! Three properties shape the whole loop.
//!
//! **Verification costs nothing and never fails for want of a lookup.** A `did:dht` IS its
//! ed25519 public key, so a record is checked against the string it carries — no packet, no
//! prior contact. So there is no verification deficit to report, ever, and the only thing a
//! holder cannot prove by holding a signature is that an endorsement still STANDS.
//!
//! **Which makes retention the honest thing to publish.** A record is withdrawn by being
//! removed from its actor's directory, so noticing means re-checking that directory. This
//! loop does exactly that every pass, and stamps a subject's tally with the time only when
//! EVERY actor behind it was reached — so a stale check reads as stale instead of being
//! quietly presented as fresh.
//!
//! Re-checking is usually not re-reading. Sia is content-addressed, so an actor's directory
//! pointer is an exact validator: unchanged means byte-identical, which proves their
//! endorsements still stand without downloading anything. In steady state a pass is one DHT
//! resolve per actor and no Sia reads at all, and retention — the reason it repeats — turns
//! out to be the cheap part rather than the expensive one.
//!
//! **An absence only means withdrawal when we actually looked.** An actor we couldn't
//! reach keeps their records: treating unreachable as withdrawn would empty a count on a
//! bad network, and deletion-by-absence is the mistake this codebase has already made
//! twice, in the orphan sweep and in settings.
//!
//! **A crawl cannot reach strangers, so knocks land here too.** It only ever finds
//! endorsements from people whose directories it has reason to read — someone outside the
//! graph has no such directory as far as we are concerned. Their endorsement arrives by
//! `/hey`, and this loop is where it becomes a count, for two reasons that both point
//! here: matching a subject needs the table of what this identity publishes, and a record
//! that doesn't mark its subject as touched is one the fold never re-runs, so the knock
//! would sit in the log without moving a number.
//!
//! A knocked record is held to the same bar as a crawled one — signed by the actor it
//! names, and about something we publish — plus one a crawled record doesn't need: it may
//! not displace something NEWER. A directory read is current state at the source, so it
//! wins outright; a knock is an assertion somebody sent us, and a replayed old one must
//! not be able to undo what has happened since.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{
    api::{Doc, DocsApi},
    engine::LiveEvent,
    AuthorId, Capability, NamespaceSecret,
};
use n0_future::StreamExt as _;
use pin_engagement::{Aggregate, Endorsement, Retraction};

use crate::{read_record, read_settings, SettingsView};

/// Everything a pass needs.
pub struct EngagementContext<N: crate::net::Network> {
    /// Which held comments this identity publishes. Defaults to everything — see
    /// `comments::CommentPolicy` for why that is the shipped answer and not the eventual one.
    pub comment_policy: crate::comments::CommentPolicy,
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// Channel docs are opened here to publish a tally into them, the same way the
    /// channel-doc loop opens them to serve a manifest.
    pub docs: DocsApi,
    /// A connected Sia session: a directory's records live in a blob, and reading somebody
    /// else's endorsements means downloading it.
    pub sia: Arc<pin_sia::Session>,
    /// How this pass reads somebody else: resolve their key, download their directory.
    /// Beside `sia` rather than replacing it, because a fold also PUBLISHES, and the
    /// seam is only over the two reads a crawl makes.
    pub net: N,
    pub app_key: [u8; 32],
    /// Knocks parked by whatever is serving `/hey` on this instance. Drained here rather
    /// than in a loop of its own, because turning one into a count needs this pass's
    /// subject table and has to mark the subject touched so the tally is re-folded.
    pub inbox: pin_rpc::HeyInbox,
    /// This instance's node id, which every record it is first to hold is stamped with.
    pub instance_id: String,
    /// Held while a tally is folded, so a pass and a knock never fold at once. A fold reads
    /// the log as it stands when it lists it, and one listed before another's write but
    /// published after it would put back a count that write had moved.
    pub fold_lock: FoldLock,
    /// Held while a channel's floor is uploaded, so the pass and the floor lane never upload
    /// one at once: two uploads of one floor would each record its object and leave the
    /// other's behind.
    pub floor_lock: FoldLock,
    /// When each pending mention pointer is next read, so one that will not settle is asked
    /// about less and less. Memory only: a restart reads them all once more.
    pub pointer_checks: crate::mentions::PointerChecks,
    /// What a command asks of this loop: a pass now, which never crawls.
    pub asks: crate::Asks,
}

/// One fold at a time, whoever is folding. A token in a one-slot channel: taking it holds
/// the lock, putting it back releases it, which needs no runtime the browser lacks.
#[derive(Clone)]
pub struct FoldLock {
    take: async_channel::Receiver<()>,
    give: async_channel::Sender<()>,
    /// Who holds it now, for a waiter's log line.
    holder: std::sync::Arc<std::sync::Mutex<String>>,
}

impl Default for FoldLock {
    fn default() -> Self {
        let (give, take) = async_channel::bounded(1);
        let _ = give.try_send(());
        Self {
            take,
            give,
            holder: Default::default(),
        }
    }
}

/// How long a holder may wait on another before the wait is said. For the fold lock the
/// other is holding it through local reads and writes and no network; for the floor lock,
/// through Sia uploads, which this is short of.
const FOLD_WAIT_SAID: Duration = Duration::from_secs(10);

impl FoldLock {
    /// Wait for the lock, saying so when the wait runs long.
    pub(crate) async fn hold(&self, who: &str) -> FoldHeld<'_> {
        let asked = n0_future::time::Instant::now();
        let held_by = self.holder.lock().map(|h| h.clone()).unwrap_or_default();
        let _ = self.take.recv().await;
        let waited = asked.elapsed();
        if waited >= FOLD_WAIT_SAID {
            log::warn!(
                "curator {who}: waited {}s for {} to finish",
                waited.as_secs(),
                if held_by.is_empty() {
                    "the other holder"
                } else {
                    held_by.as_str()
                }
            );
        }
        if let Ok(mut holder) = self.holder.lock() {
            *holder = who.to_string();
        }
        FoldHeld(self)
    }
}

/// The lock, held until dropped.
pub(crate) struct FoldHeld<'a>(&'a FoldLock);

impl Drop for FoldHeld<'_> {
    fn drop(&mut self) {
        let _ = self.0.give.try_send(());
    }
}

/// One failed publish, cut to a log line's worth: a transport error can run to several
/// hundred characters, and what failed is in the first few.
fn problem(channel_id: &str, what: &str, error: &str) -> String {
    const MAX: usize = 160;
    let error = match error.char_indices().nth(MAX) {
        Some((at, _)) => format!("{}…", &error[..at]),
        None => error.to_string(),
    };
    format!("{channel_id}: {what}: {error}")
}

/// What one pass did. Reported rather than summarised, because "reached nobody" and "found
/// nothing" are different states and an instance that can't tell you which is not much use.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EngagementOutcome {
    /// Actors whose endorsements were read this pass — by download, or by confirming their
    /// directory pointer hadn't moved.
    pub reached: usize,
    /// Of those, the ones confirmed by pointer alone, with no download. The number this
    /// loop most wants to be large: it is the whole graph in steady state.
    pub skipped: usize,
    /// Actors in the graph we couldn't read. Their held records stay.
    pub unreachable: usize,
    /// Records newly held, or updated because their content moved.
    pub added: usize,
    /// Records withdrawn — gone from an actor's directory that we DID read.
    pub withdrawn: usize,
    /// Records from somebody this identity has blocked, not taken in. A local diagnostic,
    /// published nowhere, for the same reason as `CommentsOutcome::withheld`.
    pub held_back: usize,
    /// Subjects re-folded this pass, whether or not their tally then moved. The work a pass
    /// did, where `tallies` is what it changed: a fold-only pass folds what moved, and a
    /// crawling pass folds everything this identity holds a record for.
    pub folded: usize,
    /// Of `folded`, subjects folded because the doc said one was owed: a mark left by an
    /// instance that stopped between holding a record and folding its subject, this one or
    /// another of this identity's. Above zero after a start means work was finished that
    /// would otherwise have waited for a crawl.
    pub owed: usize,
    /// Marks left standing because their subject would not fold; the next step retries them.
    pub owed_left: usize,
    /// Whether this report is from taking knocks rather than from a pass.
    pub knocks_taken: bool,
    /// Whether this report is from the floor lane: uploads a knock's folds left to it.
    pub floor_lane: bool,
    /// Owned channels whose floor a knock's folds moved, for the floor lane to upload. Not
    /// reported: the floor lane's own report says what was uploaded.
    pub floors_due: BTreeSet<String>,
    /// Moved knocks from somebody this identity follows, queued to be read now.
    pub moved: usize,
    /// Channels whose floor was checked: those whose subjects folded, and every owned one on
    /// a crawling pass. What a pass read to decide whether to upload, where `published` is
    /// what it uploaded.
    pub floors: usize,
    /// Subjects whose tally was rewritten.
    pub tallies: usize,
    /// Subjects whose tally was removed because nothing endorses them any more.
    pub cleared: usize,
    /// Endorsements that named something this identity doesn't publish. Ordinary: an
    /// actor's directory holds everything they endorsed, most of it somebody else's.
    pub not_ours: usize,
    /// Records that failed verification. Not an error — a forgery failing is the system
    /// working — but worth counting, because a number that climbs is worth knowing about.
    pub rejected: usize,
    /// Knocked records taken into the log this pass. The out-of-graph half: engagement
    /// from someone whose directory this identity has no reason to read.
    pub knocked: usize,
    /// Knocks that named something we publish but were older than what is already held.
    /// A replay, or a duplicate the sender retried — harmless either way, and counted so
    /// a climbing number is visible.
    pub stale_knocks: usize,
    /// Knocks whose signature didn't hold up.
    ///
    /// Counted apart from the crawl's `rejected`, and likewise `knocks_not_ours` from
    /// `not_ours`, because the two mean opposite things. Reading somebody's directory
    /// turns up everything they ever endorsed, nearly all of it other people's — so a
    /// crawl's `not_ours` is the ordinary case and says nothing. A KNOCK was aimed at us
    /// deliberately, so one we discard is a real disagreement about what we publish or who
    /// signed it, and blurring the two hid exactly that.
    pub knocks_rejected: usize,
    /// Knocks about a subject this identity doesn't publish.
    pub knocks_not_ours: usize,
    /// Knocks turned away before this pass saw them, because the inbox was FULL.
    ///
    /// The only outcome here that is not about a record — it is about this instance not
    /// keeping up. Nothing is lost by a refusal: the sender writes no delivery mark and
    /// re-knocks on its own cadence forever. What it costs is DELAY, one sender's retry
    /// period per refusal, and the reason it is counted is that the state it signals was
    /// otherwise indistinguishable from nobody knocking at all.
    ///
    /// A number that climbs means arrivals are outrunning the drain, which is a different
    /// problem from any of the fields above and wants a different answer: those are about
    /// what a record says, this is about throughput.
    pub knocks_refused: usize,
    /// Held records removed because their actor said so. The out-of-graph half of a
    /// withdrawal: `withdrawn` covers a record gone from a directory we READ, which never
    /// happens for an actor whose directory this identity has no reason to read.
    pub retractions_applied: usize,
    /// Retractions whose signature or `op` didn't hold up. Counted apart from
    /// `knocks_rejected` for the same reason that one is counted apart from `rejected`:
    /// a forged withdrawal is an attempt to take down somebody else's count, which is a
    /// different thing to watch than a forged endorsement.
    pub retractions_rejected: usize,
    /// Retractions about a subject this identity doesn't publish.
    pub retractions_not_ours: usize,
    /// Retractions there was nothing to apply: no record held, older than what is held, or
    /// contradicted by the actor's own directory this pass. All ordinary, none an error.
    pub retractions_ignored: usize,
    /// Channels whose tallies were republished to Sia and the DHT — the floor rung, and
    /// the only copy a reader without a live replica ever sees. Zero on a quiet pass:
    /// the publish is fingerprinted on the counts themselves.
    pub published: usize,
    /// Channels whose floor publish failed. Retried next pass, and it will be: the
    /// fingerprint doesn't advance until one succeeds.
    pub publish_failed: usize,
    /// Bands of member trees uploaded: the ones a join or a removal moved.
    pub members_published: usize,
    /// Channels whose member tree failed to publish. Retried next pass: a band's
    /// fingerprint is recorded only once it lands, and the pointer moves only after.
    pub members_failed: usize,
    /// What each failed publish said, as `<channelID>: <what>: <error>`, for the log line —
    /// a count says something keeps failing, and this says what.
    pub problems: Vec<String>,
    /// Each knock turned away this pass — rejected or not ours — as one line saying which and
    /// why, for the log. A knock gets no reply and the sender never sends it again, so this
    /// is the only trace one leaves; published nowhere, like every count of what was held
    /// back.
    pub turned_away: Vec<String>,
    /// Invitations to this identity, by knock or found in a directory read this pass, that
    /// recorded a new membership.
    pub invitations: usize,
    /// Requests to read this identity's private channels, or withdrawals of them, taken
    /// into its inbox this pass.
    pub requests: usize,
    /// Denials of this identity's own requests, taken from a knock this pass.
    pub denials: usize,
    /// Members of this identity's private channels who left by withdrawing their follow,
    /// and whose seat was removed this pass.
    pub members_left: usize,
    /// One line per member tree whose `_m` pointer this pass signed: where, naming what,
    /// and what reading it straight back answered. For the log — so that a member left
    /// waiting on a key can be told from an author who never signed, or a DHT that dropped
    /// the record, without a probe.
    pub members_pointed: Vec<String>,
    /// What the comment lane did with its half of the same drain.
    pub comments: crate::comments::CommentsOutcome,
    /// What the scan for posts mentioning this identity did.
    pub mentions: crate::mentions::MentionsOutcome,
}

/// Where a subject lives, so its tally reaches the right channel's doc.
pub(crate) type SubjectTable = HashMap<String, String>;

/// What a pass may take IN: every subject this identity publishes, and every comment it
/// wrote on somebody else's post.
///
/// A record about one of those comments — a like, a reply — is the commenter's to be told
/// of, so it is held, and Activity lists it. It is never folded here: the host whose post
/// the comment is under publishes what is done to it, and the fold looks subjects up in
/// the table it publishes by, where these are absent. The value beside each is never read.
async fn with_own_comments<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    subjects: &SubjectTable,
    own_did: &str,
) -> SubjectTable {
    let mut intake = subjects.clone();
    for comment in crate::comments::own(ctx).await {
        intake
            .entry(comment.comment_id())
            .or_insert_with(|| own_did.to_string());
    }
    intake
}

/// Every subject this identity publishes: itself, one per public channel, one per post, one
/// per attachment.
///
/// Built by opening each owned channel's manifest, which is what makes matching possible at
/// all — a subject is a hash, so the only way to recognise one is to recompute it over
/// something you already hold. That is also what keeps an unlisted channel's counts private:
/// nobody without K can compute its subjects, so nobody else can tell what a record for one
/// refers to.
async fn own_subjects<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
) -> Result<SubjectTable, String> {
    let mut table = SubjectTable::new();
    // This identity is a subject of its own, because it can be followed as a person. Filed
    // under its own did, which the fold routes to the person tally rather than to any
    // channel's doc. It also means no identity has nothing to count: a follow can be knocked
    // at one that has never posted, and has to be taken rather than dropped as not ours.
    table.insert(own_did.to_string(), own_did.to_string());
    for owned in &settings.my_channels {
        // A channel is a subject of its own, because it can be followed — and a follow
        // names the channel, not any post in it, so its tally sits beside the posts' in the
        // channel's doc. Every known tier: a public one by anybody, a private or secret one
        // by its members. Unknown visibility is none of them. Before the manifest check,
        // since a channel with no posts yet is still one somebody can follow.
        if matches!(
            owned.visibility.as_deref(),
            Some("public" | "private" | "secret")
        ) {
            table.insert(owned.channel_id.clone(), owned.channel_id.clone());
        }
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            continue;
        };
        let Ok(Some(sealed)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &owned.channel_id,
        )
        .await
        else {
            // No manifest recorded yet — nothing published, so nothing to be endorsed.
            continue;
        };
        let Ok(blob) = String::from_utf8(sealed) else {
            continue;
        };
        // Through the channel's own open, which reads the head, and never a raw decrypt: the
        // record is the published object, and only `pin_channel` knows its layout.
        // As its author, at whatever epoch it was sealed: a members-only channel's manifest
        // carries no read key.
        let _ = own_did;
        let Ok((json, _)) =
            pin_channel::open_as_author(&ctx.app_key, &k, &blob, pin_channel::Kind::Manifest)
        else {
            continue;
        };
        let Ok(json) = String::from_utf8(json) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<pin_manifest::ChannelManifest>(&json) else {
            continue;
        };

        for item in &manifest.items {
            table.insert(
                pin_crypto::engagement_subject(&owned.channel_id, &item.published_at),
                owned.channel_id.clone(),
            );
            for att in item.attachments.iter().flatten() {
                // An attachment with no content hash has no identity, so no subject. Its
                // count is simply absent, which is better than one attached to the wrong
                // file.
                if let Some(hash) = &att.content_hash {
                    table.insert(
                        pin_crypto::attachment_subject(&owned.channel_id, &item.published_at, hash),
                        owned.channel_id.clone(),
                    );
                }
            }
        }
    }

    // Then the comments held on those posts, each a subject of its own. A comment is
    // engageable and the host folds that engagement, so it has to pass the same gate a post
    // does — and a reply, which names a comment rather than a post, comes in through here
    // too. Added after the posts because a comment's channel is looked up by the post it is
    // about.
    for (id, channel_id) in crate::comments::held_as_subjects(&ctx.doc, ctx.author_id, &table).await
    {
        table.insert(id, channel_id);
    }
    Ok(table)
}

/// What a member pointer's key answered when read back.
enum ReadBack {
    Found,
    Absent,
    Unreadable(String),
    /// The key names some other object: a generation this identity superseded, or one a
    /// K-holder signed.
    Other(String),
}

impl std::fmt::Display for ReadBack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadBack::Found => write!(f, "found"),
            ReadBack::Absent => write!(f, "absent"),
            ReadBack::Unreadable(e) => write!(f, "unreadable ({e})"),
            ReadBack::Other(url) => write!(f, "names another object {}", object_id_of(url)),
        }
    }
}

/// The member pointer this identity last signed for a channel, and what its key answers now.
async fn read_back<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    channel_key: &[u8; 32],
) -> (String, Option<String>, ReadBack) {
    let key = pin_channel::members_locator_key(channel_key).unwrap_or_else(|e| format!("<{e}>"));
    let published_key = pin_derive::published_key(&ctx.app_key);
    let signed = crate::read_published(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &published_key,
        &pin_derive::published_members_rkey(channel_id),
    )
    .await
    .and_then(|p| p.url);
    let answer = match ctx.net.resolve(&key).await {
        Err(e) => ReadBack::Unreadable(e),
        Ok(records) => match pin_channel::members_url_in(&records) {
            None => ReadBack::Absent,
            Some(url) if Some(&url) == signed.as_ref() => ReadBack::Found,
            Some(url) => ReadBack::Other(url),
        },
    };
    (key, signed, answer)
}

fn report_line(channel_id: &str, key: &str, signed: Option<&str>, answer: &ReadBack) -> String {
    format!(
        "{channel_id}: signed _m at {key} naming {}; read back: {answer}",
        signed.map(object_id_of).unwrap_or("nothing recorded")
    )
}

/// How long a pass waits before each re-read of a member pointer that did not read back,
/// and so how many times it re-signs one. A new member waits on this pointer and nothing
/// else, so a pass sees it through rather than leaving it to the keep-alive, half an hour
/// away.
pub(crate) const POINTER_RETRY_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
];

/// Read a member pointer just signed back, and while its key answers with nothing or with
/// another object, sign it again and read again after each of `waits` — with none, a single
/// read that only reports. The line names the key and the object, and tells found from
/// absent from unreadable from a key naming some other object, the four things a log reader
/// has to separate. A key that cannot be
/// read is read again without re-signing, since the signature is not what failed. Answers the
/// log line, which says how many re-signs it took.
pub(crate) async fn see_pointer_through<N: crate::net::Network, S: crate::members::MembersSink>(
    ctx: &EngagementContext<N>,
    sink: &S,
    channel_id: &str,
    channel_key: &[u8; 32],
    waits: &[Duration],
) -> String {
    let mut resigned = 0;
    let mut tries = waits.iter();
    loop {
        let (key, signed, answer) = read_back(ctx, channel_id, channel_key).await;
        let line = report_line(channel_id, &key, signed.as_deref(), &answer);
        let line = if resigned > 0 {
            format!("{line} after {resigned} re-sign(s)")
        } else {
            line
        };
        let (Some(wait), Some(url)) = (tries.next(), signed.as_deref()) else {
            return line;
        };
        match answer {
            ReadBack::Found => return line,
            ReadBack::Absent | ReadBack::Other(_) => {
                if let Err(e) = sink.point(channel_key, url).await {
                    return format!("{line}; re-signing failed: {e}");
                }
                resigned += 1;
            }
            ReadBack::Unreadable(_) => {}
        }
        n0_future::time::sleep(*wait).await;
    }
}

/// The object id in a Sia share URL, which is its path segment after `objects/` — short
/// enough for a log line, and enough to tell two generations apart.
fn object_id_of(url: &str) -> &str {
    url.split("/objects/")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
}

/// Whether a withdrawal is a member leaving one of this identity's members-only channels: a
/// follow, of a channel it owns that is private or secret, where following and membership
/// are one.
fn leaves_members_channel(record: &Retraction, settings: &SettingsView) -> bool {
    record.kind == pin_engagement::KIND_FOLLOW && crate::members_only(settings, &record.subject)
}

/// Who this identity has blocked, whose records no count it publishes may include.
///
/// Never itself: a count without its own author's records would say this identity was not
/// keeping its own posts.
async fn blocked_actors<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    own_did: &str,
) -> Result<BTreeSet<String>, String> {
    let held = crate::moderation::read_moderation(&ctx.doc, &ctx.blobs, ctx.author_id).await?;
    Ok(held
        .blocked
        .into_keys()
        .filter(|did| did != own_did)
        .collect())
}

/// A fingerprint of the block list.
fn blocked_fingerprint(blocked: &BTreeSet<String>) -> String {
    let joined: Vec<&str> = blocked.iter().map(String::as_str).collect();
    pin_crypto::content_hash(joined.join("\n").as_bytes())
}

/// The block-list fingerprint the counts were last folded under.
async fn read_block_mark<N: crate::net::Network>(ctx: &EngagementContext<N>) -> Option<String> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::BLOCK_MARK_COLLECTION,
        pin_derive::BLOCK_MARK_RKEY,
    )
    .await
    .ok()??;
    String::from_utf8(raw).ok()
}

/// The placeholders a conversation publishes for comments withheld from it, newest first
/// and then by address, so two instances holding the same log publish the same list.
fn withheld_in_place(comments: &[Endorsement]) -> Vec<pin_engagement::WithheldComment> {
    let mut out: Vec<pin_engagement::WithheldComment> = comments
        .iter()
        .map(|c| pin_engagement::WithheldComment {
            id: c.comment_id(),
            created_at: c.created_at.clone(),
        })
        .collect();
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// A fingerprint of a channel's standing members.
fn audience_fingerprint(members: &BTreeSet<String>) -> String {
    let joined: Vec<&str> = members.iter().map(String::as_str).collect();
    pin_crypto::content_hash(joined.join("\n").as_bytes())
}

/// The audience fingerprint a channel's counts were last folded under.
async fn read_audience_mark<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
) -> Option<String> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::AUDIENCE_COLLECTION,
        channel_id,
    )
    .await
    .ok()??;
    String::from_utf8(raw).ok()
}

/// Whose records a channel's counts may be folded from.
#[derive(Clone)]
enum Audience {
    /// Anyone's: a public channel, read by whoever holds K.
    Anyone,
    /// The members standing now, and the author. On a channel only members may read, a
    /// record from anybody else is not from its audience — somebody removed, whose own
    /// Curator still holds the old key and goes on endorsing, or a stranger who knocked.
    Members(BTreeSet<String>),
}

impl Audience {
    fn admits(&self, actor: &str, own_did: &str) -> bool {
        match self {
            Audience::Anyone => true,
            Audience::Members(members) => actor == own_did || members.contains(actor),
        }
    }
}

/// The audience of one channel this identity owns, from its tier and its roster.
///
/// An error when the roster will not read, never an empty audience: an unreadable seating
/// might be a removal, and folding without it would count somebody out, or in, on a guess.
async fn audience_of<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    channel_id: &str,
) -> Result<Audience, String> {
    let members_only = settings
        .my_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .is_some_and(|c| matches!(c.visibility.as_deref(), Some("private" | "secret")));
    if !members_only {
        return Ok(Audience::Anyone);
    }
    let seats = crate::members::roster(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id).await?;
    Ok(Audience::Members(
        seats
            .into_iter()
            .filter(|s| s.removed_at.is_none())
            .map(|s| s.did)
            .collect(),
    ))
}

/// Fold the people following this identity as a PERSON into its person tally.
///
/// Follows only: a subject that is a did has no post to like or pin, and anything else filed
/// under it would be a count nobody reads. Written to the main doc rather than a channel's,
/// since a person has no channel doc; the identity loop publishes it in the directory blob.
/// Gated on substance like every tally — the fold stamps the time it ran, and the directory
/// blob is re-uploaded whenever this record's bytes move.
async fn fold_person<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    log_rkeys: &[String],
    own_did: &str,
    blocked: &BTreeSet<String>,
    reached: &BTreeSet<String>,
    now_iso: &str,
    outcome: &mut EngagementOutcome,
) -> Result<(), String> {
    let follows: Vec<Endorsement> = log_records_for(ctx, log_rkeys, own_did)
        .await
        .into_iter()
        .filter(|r| r.kind == pin_engagement::KIND_FOLLOW && !blocked.contains(&r.actor))
        .collect();
    let held = read_person_tally(&ctx.doc, &ctx.blobs, ctx.author_id).await;
    if follows.is_empty() {
        if held.is_some() {
            let _ = crate::delete_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::PERSON_TALLY_COLLECTION,
                pin_derive::PERSON_TALLY_RKEY,
            )
            .await;
            outcome.cleared += 1;
        }
        return Ok(());
    }
    let retention = if all_confirmed(&follows, reached, &[], &BTreeSet::new()) {
        Some(now_iso.to_string())
    } else {
        retention_of(held.as_ref())
    };
    let aggregate = pin_engagement::fold(&follows, retention, now_iso.to_string())?;
    if !crate::cache_is_current(held.as_ref(), &aggregate) {
        let bytes = serde_json::to_vec(&aggregate).map_err(|e| format!("encode tally: {e}"))?;
        crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::PERSON_TALLY_COLLECTION,
            pin_derive::PERSON_TALLY_RKEY,
            bytes,
        )
        .await
        .map_err(|e| format!("write person tally: {e}"))?;
        outcome.tallies += 1;
    }
    Ok(())
}

/// This identity's person tally, as last folded.
pub(crate) async fn read_person_tally(
    doc: &Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
) -> Option<Aggregate> {
    let raw = read_record(
        doc,
        blobs,
        author_id,
        pin_derive::PERSON_TALLY_COLLECTION,
        pin_derive::PERSON_TALLY_RKEY,
    )
    .await
    .ok()??;
    serde_json::from_slice(&raw).ok()
}

/// The key of one channel this identity publishes, from its settings.
fn owned_channel_key(settings: &SettingsView, channel_id: &str) -> Option<[u8; 32]> {
    settings
        .my_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .and_then(|c| pin_crypto::channel_key_from_base64(&c.channel_key))
}

/// The content keys of the channels this identity publishes.
///
/// What opens a comment somebody left on a channel of ours that isn't public: its record is
/// sealed under that channel's content key in the commenter's own world-readable blob, so
/// reading it back means holding the key the post was read with. Own channels only — a
/// comment on anyone else's has no subject of ours to match, so opening it would buy nothing.
///
/// EVERY epoch's key for a members-only channel, up to `epochs` gives as its current one:
/// a comment stays sealed under the epoch it was written in, and the author is the one
/// reader who can derive them all. A channel with no entry there is at its first epoch.
fn own_channel_keys(
    app_key: &[u8; 32],
    settings: &SettingsView,
    epochs: &HashMap<String, u32>,
) -> Vec<[u8; 32]> {
    let mut out = Vec::new();
    for c in &settings.my_channels {
        // A key that will not decode is a channel nothing can be sealed under.
        if pin_crypto::channel_key_from_base64(&c.channel_key).is_none() {
            continue;
        }
        let current = epochs.get(&c.channel_id).copied().unwrap_or(0);
        for epoch in pin_derive::INITIAL_EPOCH..=current {
            out.push(pin_derive::channel_content_key(
                app_key,
                &c.channel_id,
                epoch,
            ));
        }
    }
    out
}

/// The current epoch of each of this identity's members-only channels.
async fn own_epochs<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for c in &settings.my_channels {
        let Some(k) = pin_crypto::channel_key_from_base64(&c.channel_key) else {
            continue;
        };
        if let Ok(sealing) = crate::channel_sealing(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &ctx.app_key,
            settings,
            &k,
        )
        .await
        {
            out.insert(c.channel_id.clone(), sealing.content.epoch);
        }
    }
    out
}

/// The identities whose endorsements this pass will look for.
///
/// Everyone this identity has a reason to read: the channels it follows, the people it
/// follows wholesale, and the authors it subscribes to. A crawl reaches no further, and
/// deliberately — engagement from outside the graph comes by knock.
/// Queue everybody a graph actor's directory names that nothing here has read — who they
/// follow and who their endorsements name — so following somebody reaches past them now,
/// rather than at discovery's next pass. Never anybody in the graph, whom this pass reads
/// itself, nor this identity (in the graph by construction).
async fn queue_leads<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    record: &crate::DirectoryRecord,
    graph: &BTreeSet<String>,
) {
    crate::discover::queue_unread(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.asks,
        crate::discover::leads_of(record),
        graph,
        crate::discover::NAMED_BY_A_READ,
    )
    .await;
}

/// Whether a knock says its sender's directory moved.
pub(crate) fn is_moved_knock(value: &serde_json::Value) -> bool {
    value.get("moved").is_some()
}

/// Queue, at `Hinted`, whoever a moved knock names — only somebody this identity follows.
/// A knock about anybody else is dropped, so a stranger cannot spend this identity's reads;
/// the worst a forged one does is re-read somebody followed, once. Returns how many.
fn take_moved(
    settings: &SettingsView,
    own_did: &str,
    knocks: &[serde_json::Value],
    asks: &crate::Asks,
) -> usize {
    let followed = graph_actors(settings);
    let mut queued = 0;
    for did in knocks.iter().filter_map(|k| k["moved"].as_str()) {
        if did != own_did && followed.contains(did) {
            asks.resolve(did, crate::Priority::Hinted);
            queued += 1;
        }
    }
    queued
}

pub(crate) fn graph_actors(settings: &SettingsView) -> BTreeSet<String> {
    let mut actors = BTreeSet::new();
    for f in &settings.follows {
        if let Some(did) = f.get("didDht").and_then(|v| v.as_str()) {
            actors.insert(did.to_string());
        }
    }
    for did in &settings.handle_follows {
        actors.insert(did.clone());
    }
    for sub in &settings.subscriptions {
        if let Some(did) = sub.did_dht.as_deref() {
            actors.insert(did.to_string());
        }
    }
    actors
}

/// The people followed wholesale that this device holds no directory record for.
///
/// Following a person reads their profile feed out of that record, so until one is held
/// they show nothing. A pass woken by this identity's own write reads them rather than
/// leaving it to the next crawl, which could be ten minutes off. Once a record is held they
/// drop out, so each new follow costs one read; somebody who could not be reached waits for
/// the crawl rather than being retried on every wake.
async fn unread_follows<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for did in &settings.handle_follows {
        if crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, did)
            .await
            .is_none()
        {
            out.insert(did.clone());
        }
    }
    out
}

/// What the crawl last read to completion for one actor.
///
/// Only ever written after a directory was downloaded AND parsed. Recording a pointer we
/// merely SAW would skip that actor forever on the strength of a download that failed —
/// the same "advance only on success" rule the settings mirror's fingerprint follows.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
struct CrawlMark {
    url: String,
    epoch: u32,
}

/// Bumped when what we EXTRACT from a directory changes — a new endorsement kind, a schema
/// move, a fix to the parse.
///
/// An unchanged pointer proves the bytes are identical; it says nothing about whether our
/// reading of them is still current. Without this, changing the parse would skip every
/// actor indefinitely and the change would never take effect on anyone already crawled.
/// 2 widened the extraction from endorsements alone to the whole directory: the profile,
/// the advertised channels and the follows now become a `discover` record, so every actor
/// already crawled has to be read once more to produce one.
const CRAWL_EPOCH: u32 = 2;

/// Whether an actor's directory can be answered from the log instead of downloaded.
///
/// Named rather than inlined because skipping is the dangerous direction: a wrong "no"
/// costs one download, a wrong "yes" means never reading that actor again. Both reasons to
/// say no — no mark at all, and a mark from an older parse — are easy to lose in a `==`.
fn may_skip(held: Option<&CrawlMark>, current: &CrawlMark) -> bool {
    held == Some(current)
}

use crate::discover::resolve_directory;

/// The mark held for an actor, or None if we've never read them to completion.
async fn read_crawl_mark<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    did: &str,
) -> Option<CrawlMark> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::CRAWL_COLLECTION,
        did,
    )
    .await
    .ok()??;
    serde_json::from_slice(&raw).ok()
}

/// Record that this actor's directory was read to completion at this pointer.
///
/// Skipped when it would write what is already there: every write to this doc is a change
/// announced to every instance syncing it, and a pass that changed nothing should be silent.
async fn write_crawl_mark<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    did: &str,
    mark: &CrawlMark,
) {
    if read_crawl_mark(ctx, did).await.as_ref() == Some(mark) {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(mark) else {
        return;
    };
    let _ = crate::write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::CRAWL_COLLECTION,
        did,
        bytes,
    )
    .await;
}

/// The endorsements this identity already holds from one actor, read back out of the log.
///
/// What a skipped download would have produced, and exactly equivalent to it: the log holds
/// what we extracted from that same blob last time, and the blob is byte-identical. Only the
/// subjects we publish are in there, so an actor's endorsements of OTHER people's posts —
/// discarded on a real read anyway — simply don't appear.
async fn held_endorsements<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    rkeys: &[String],
) -> Vec<Endorsement> {
    let mut out = Vec::new();
    for rkey in rkeys {
        let Ok(Some(raw)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            rkey,
        )
        .await
        else {
            continue;
        };
        if let Ok(record) = serde_json::from_slice::<Endorsement>(&raw) {
            out.push(record);
        }
    }
    out
}

/// Whether a log key belongs in one subject's fold.
///
/// The subject comes from PARSING rather than from a prefix match, so a key this version
/// can't address is left out of the count rather than half-read into it. Every key starts
/// with its subject, so a prefix test would take one anyway — and a record folded under a
/// key nothing can address is one that can never be withdrawn either.
fn folds_into(rkey: &str, subject: &str) -> bool {
    matches!(pin_derive::parse_engagement_log_rkey(rkey), Some((s, _, _)) if s == subject)
}

/// Every record this identity holds about one subject.
///
/// A scan of the log, which is keyed subject-first for exactly this. Unreadable entries
/// are skipped rather than failing the fold: one bad record must not take a whole count
/// with it.
pub(crate) async fn log_records_for<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    rkeys: &[String],
    subject: &str,
) -> Vec<Endorsement> {
    let mut out = Vec::new();
    for rkey in rkeys.iter().filter(|k| folds_into(k, subject)) {
        let Ok(Some(raw)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            rkey,
        )
        .await
        else {
            continue;
        };
        if let Ok(record) = serde_json::from_slice::<Endorsement>(&raw) {
            out.push(record);
        }
    }
    out
}

/// Where one record belongs in the log.
///
/// Derived from the record itself, so everything that has to agree on a record's address
/// — the working set, the write, the lookup a knock is compared against — asks the same
/// question of the same thing rather than each assembling an answer.
fn log_key(record: &Endorsement) -> String {
    pin_derive::engagement_log_rkey(&record.subject, &record.kind, &record.actor)
}

/// When the record already held at one log key says it was made, if there is one.
///
/// What a knock is compared against, so a replayed record can't displace something newer.
/// Unreadable counts as absent, which lets the knock through — the write path compares
/// bytes before writing anyway, so the worst case is re-writing what is already there.
async fn held_created_at<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    rkey: &str,
) -> Option<String> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::ENGAGEMENT_LOG_COLLECTION,
        rkey,
    )
    .await
    .ok()??;
    serde_json::from_slice::<Endorsement>(&raw)
        .ok()
        .map(|e| e.created_at)
}

/// One endorsement as a directory carries it: in the clear, or boxed to whoever it is for.
///
/// A box is a follow of a private channel, sealed to that channel's author because who
/// follows it is who belongs to it. `None` for a box this identity cannot open, which is the
/// ordinary case — most boxes in somebody's directory are for other authors — and nothing
/// about the box says whose it is, so every one is tried.
fn open_published_endorsement(
    value: &serde_json::Value,
    enc_seed: &[u8; 32],
) -> Option<Endorsement> {
    match value
        .get(crate::identity::BOXED_FIELD)
        .and_then(|v| v.as_str())
    {
        Some(sealed) => {
            let sealed = pin_crypto::b64_decode(sealed)?;
            let plain = pin_crypto::open_sealed(enc_seed, &sealed).ok()?;
            serde_json::from_slice(&plain).ok()
        }
        None => serde_json::from_value(value.clone()).ok(),
    }
}

/// One actor's current endorsements, plus where their comments are, from one download of
/// their published directory.
///
/// Both halves out of one read deliberately. The comments live in a blob of their own, and
/// the only thing that says where is this document — so a comment lane resolving and
/// downloading the directory for itself would double the Sia reads for every actor in the
/// graph, and those are the slow, flaky half of a pass.
///
/// Errors mean "couldn't read", which is what keeps their held records alive. An actor who
/// has published a directory with no endorsements returns an empty list — a real answer,
/// and the one that withdraws.
async fn download_directory<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    did: &str,
    url: &str,
) -> Result<
    (
        Vec<Endorsement>,
        crate::comments::CommentsAt,
        serde_json::Value,
    ),
    String,
> {
    let doc = crate::discover::download_directory_blob(&ctx.net, did, url).await?;

    // Read, so a directory naming no blob is a positive "they have none" — see
    // `comments::comments_at` for why that distinction is kept where it can be tested.
    let comments = crate::comments::comments_at(&doc);

    let Some(list) = doc.get("endorsements").and_then(|v| v.as_array()) else {
        // A directory from before endorsements existed, or one with none. Either way the
        // answer is "none", which is a successful read.
        return Ok((Vec::new(), comments, doc));
    };
    // Skip anything that won't parse rather than failing the actor: one malformed record
    // must not make everything else they endorsed unreadable.
    let enc_seed = pin_derive::enc_key_seed(&ctx.app_key);
    let endorsements = list
        .iter()
        .filter_map(|v| open_published_endorsement(v, &enc_seed))
        .collect();
    // The whole document travels back too. This pass came for the endorsements, but the
    // same bytes carry the profile, the advertised channels and the follows — everything
    // `discover` records — and re-reading them would mean downloading this twice.
    Ok((endorsements, comments, doc))
}

/// This identity's OWN endorsements, read straight out of the doc.
///
/// Never over the network, for the same reason a display name isn't: the published copy lags
/// local edits and may not have propagated. And they belong in the tally — an author is pin
/// #1 on their own post, so leaving themselves out would make a fresh post read zero.
async fn own_endorsements<N: crate::net::Network>(ctx: &EngagementContext<N>) -> Vec<Endorsement> {
    let rkeys = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::ENDORSE_COLLECTION)
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for rkey in rkeys {
        let Ok(Some(raw)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &rkey,
        )
        .await
        else {
            continue;
        };
        if let Ok(record) = serde_json::from_slice::<Endorsement>(&raw) {
            out.push(record);
        }
    }
    out
}

/// What a knocked record is worth once it has been looked at.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KnockVerdict {
    /// Signed, ours, and newer than anything held — take it.
    Accept,
    /// Not signed by the identity it names, or its coordinates don't hash to its subject.
    Rejected,
    /// About something this identity doesn't publish. Ordinary: a subject is a hash, and
    /// one we can't compute belongs to somebody else.
    NotOurs,
    /// Older than what is already held for this actor and subject.
    Stale,
}

/// Whether a knocked record should be taken into the log.
///
/// Verification first, because everything after it presumes a record that holds up. Then
/// the subject, because a knock about somebody else's item is not ours to count. Then
/// recency — and that last check is the one a CRAWLED record doesn't get: reading an
/// actor's directory returns their current state, so it is authoritative by construction,
/// where a knock is an assertion pushed at us and could be a replay of something long
/// since withdrawn.
///
/// `crawled` is whether this pass already read this record from the actor's own
/// directory. If it did, that reading wins outright: it came from the source, this pass,
/// and no timestamp comparison can improve on it.
pub(crate) fn knock_verdict(
    record: &Endorsement,
    subjects: &SubjectTable,
    crawled: bool,
    held_created_at: Option<&str>,
) -> KnockVerdict {
    if record.verify().is_err() {
        return KnockVerdict::Rejected;
    }
    if !subjects.contains_key(&record.subject) {
        return KnockVerdict::NotOurs;
    }
    if crawled {
        return KnockVerdict::Stale;
    }
    match held_created_at {
        None => KnockVerdict::Accept,
        Some(held) if record.supersedes(held) => KnockVerdict::Accept,
        Some(_) => KnockVerdict::Stale,
    }
}

/// What arrived in a knock. One route carries both, so the receiver has to say which.
pub(crate) enum Knocked {
    Endorse(Endorsement),
    Retract(Retraction),
}

/// Which of the two a knock's payload is.
///
/// Decided by the `op` field, which exists for exactly this and nothing else — NOT by
/// trying one parse and falling back to the other. The shapes do happen to be mutually
/// exclusive today (an endorsement requires `version`, a retraction requires `op`), but
/// that is a property of two structs that will keep changing, and this codebase has been
/// bitten twice by inferring meaning from which fields happened to be present.
/// One knock turned away, as the log says it: the lane, what was decided, the record's kind,
/// subject and sender, and the verification error when there was one.
pub(crate) fn turned_away(
    lane: &str,
    verdict: &str,
    kind: &str,
    subject: &str,
    actor: &str,
    reason: Option<String>,
) -> String {
    let reason = reason.map(|r| format!(": {r}")).unwrap_or_default();
    format!("{lane} {verdict}: {kind} on {subject} from {actor}{reason}")
}

pub(crate) fn classify_knock(value: serde_json::Value) -> Option<Knocked> {
    let retraction = value.get("op").and_then(|v| v.as_str()) == Some(pin_engagement::OP_RETRACT);
    if retraction {
        serde_json::from_value::<Retraction>(value)
            .ok()
            .map(Knocked::Retract)
    } else {
        serde_json::from_value::<Endorsement>(value)
            .ok()
            .map(Knocked::Endorse)
    }
}

/// What a knocked withdrawal is worth once it has been looked at.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RetractionVerdict {
    /// Signed, ours, and newer than the record it names — remove it.
    Accept,
    /// Not signed by the identity it names, or not claiming to be a withdrawal.
    Rejected,
    /// About something this identity doesn't publish.
    NotOurs,
    /// Nothing to remove: no record held under that key at all.
    Nothing,
    /// A record IS held, but this doesn't withdraw it — it is older, so the actor made the
    /// gesture again afterwards, or the actor's own directory still lists it.
    Stale,
}

/// Whether a knocked withdrawal should remove the record it names.
///
/// Same order as `knock_verdict` and for the same reasons, with one difference at the end:
/// a withdrawal is only worth anything against a record actually held, so "nothing held"
/// is its own answer rather than the open door it is for an endorsement.
///
/// `crawled` is whether this pass read that very endorsement from the actor's own
/// directory. If it did, the withdrawal is ignored — not because a directory is more
/// truthful than a signed message, but because `found` is written back at the end of this
/// pass, so honouring the push here would delete a record this same pass then restores.
/// Their directory catching up is what makes the withdrawal stick, and for the actors this
/// exists to serve there is no directory being read at all.
pub(crate) fn retraction_verdict(
    record: &Retraction,
    subjects: &SubjectTable,
    crawled: bool,
    held_created_at: Option<&str>,
) -> RetractionVerdict {
    if record.verify().is_err() {
        return RetractionVerdict::Rejected;
    }
    if !subjects.contains_key(&record.subject) {
        return RetractionVerdict::NotOurs;
    }
    if crawled {
        return RetractionVerdict::Stale;
    }
    match held_created_at {
        None => RetractionVerdict::Nothing,
        Some(held) if record.withdraws(held) => RetractionVerdict::Accept,
        Some(_) => RetractionVerdict::Stale,
    }
}

/// The log key a withdrawal names. Same three coordinates an endorsement is keyed by, so
/// the two must agree — a withdrawal that computed a different key would remove nothing.
fn retraction_log_key(record: &Retraction) -> String {
    pin_derive::engagement_log_rkey(&record.subject, &record.kind, &record.actor)
}

/// One pass: read the graph, take what was knocked through, hold what's verified and
/// ours, withdraw what's gone, and republish every tally that moved.
/// `crawl` says whether to go and read the graph's directories this pass. `newcomers`
/// says whether to read the people followed wholesale that no record is held for yet, on a
/// pass that is not crawling — see `unread_follows`.
///
/// The loop does two jobs whose costs are nothing alike. FOLDING is local: this identity's
/// own endorsements plus the records already held, turned into a tally. It touches no
/// network and takes milliseconds. CRAWLING is a DHT resolve and possibly a Sia download
/// per actor in the graph, which is why the loop's cadence is measured in minutes.
///
/// Pacing them together made a count that needs no network wait on one that does: publish a
/// post, and the 1 that says you are keeping it alive — derived entirely from a record you
/// just wrote — took as long to appear as reading everybody else's directories. So a
/// fold-only pass runs often and a crawling pass runs on the slow cadence.
pub async fn engagement_once<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    own_did: &str,
    now_iso: String,
    crawl: bool,
    newcomers: bool,
) -> Result<EngagementOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let subjects = own_subjects(ctx, &settings, own_did).await?;
    let intake = with_own_comments(ctx, &subjects, own_did).await;
    // A list that will not read fails the pass, leaving every count as it was published:
    // folding without it would put back somebody this identity has blocked.
    let blocked = blocked_actors(ctx, own_did).await?;
    let mut outcome = EngagementOutcome::default();
    let unread = if newcomers && !crawl {
        unread_follows(ctx, &settings).await
    } else {
        BTreeSet::new()
    };

    // What we found, keyed BY the log's own key rather than by something built to match
    // it. The two agreeing is then a property of the code instead of a thing to remember:
    // when this was a `(subject, actor)` pair it silently disagreed with a log key that
    // was meant to include the gesture, and one person's like and pin became one record.
    let mut found: BTreeMap<String, Endorsement> = BTreeMap::new();
    // Actors whose directory we actually read. Only these can withdraw anything.
    let mut reached: BTreeSet<String> = BTreeSet::new();
    // Where each of those actors keeps their comments, as this pass found out. Absent from
    // the map means their directory was not read, which the comment lane must not mistake
    // for an answer.
    let mut comments_at: BTreeMap<String, crate::comments::CommentsAt> = BTreeMap::new();
    // When each directory downloaded this pass was assembled, so a record made after it is
    // not withdrawn for being missing from it.
    let mut assembled: BTreeMap<String, String> = BTreeMap::new();

    // Ourselves first, locally.
    reached.insert(own_did.to_string());
    let mut all = vec![(own_did.to_string(), own_endorsements(ctx).await)];

    // Listed before the crawl rather than after, because an actor whose pointer hasn't
    // moved is answered from here instead of over the network.
    let held = crate::list_rkeys(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENGAGEMENT_LOG_COLLECTION,
    )
    .await
    .unwrap_or_default();
    let mut held_by_actor: HashMap<&str, Vec<String>> = HashMap::new();
    for rkey in &held {
        if let Some((_, _, actor)) = pin_derive::parse_engagement_log_rkey(rkey) {
            held_by_actor.entry(actor).or_default().push(rkey.clone());
        }
    }

    let graph = {
        let mut g = graph_actors(&settings);
        // Ourselves, because a comment on your own post is one you wrote.
        g.insert(own_did.to_string());
        g
    };

    for did in graph.iter().cloned().collect::<Vec<_>>() {
        if did == own_did {
            continue;
        }
        // A fold-only pass reads nobody, and loads nothing on their behalf either.
        //
        // Their held records still count, because a fold reads its set from the LOG and
        // never from `found`. They were loaded here from before that was true, and since
        // then only fed a comparison that always said unchanged — at one doc read per
        // record, every pass. Worse, `found` is what the knock verdicts read as "taken from
        // the actor's own directory this pass", so a graph actor's withdrawal was ignored
        // as contradicted by a reading that never happened, and waited for the crawl.
        // Nobody is marked reached, so nothing can be withdrawn by absence either.
        //
        // Except somebody followed wholesale whom nothing has read yet: their profile feed is
        // what following them shows, and it cannot be shown until their record is held.
        if !crawl && !unread.contains(&did) {
            continue;
        }
        let resolved = match resolve_directory(&ctx.net, &did).await {
            Ok(resolved) => resolved,
            Err(_) => {
                outcome.unreachable += 1;
                continue;
            }
        };

        // An unchanged pointer means byte-identical bytes, so what we extracted last time
        // IS what we would extract now. Answering from the log skips the download — the
        // heavy half, and the flaky one, since it is the QUIC path.
        let mark = CrawlMark {
            url: resolved.url.clone(),
            epoch: CRAWL_EPOCH,
        };
        if may_skip(read_crawl_mark(ctx, &did).await.as_ref(), &mark) {
            let rkeys = held_by_actor.get(did.as_str()).cloned().unwrap_or_default();
            let records = held_endorsements(ctx, &rkeys).await;
            reached.insert(did.clone());
            // Their comments pointer lives IN the directory, so a directory that hasn't
            // moved means the blob hasn't either.
            comments_at.insert(did.clone(), crate::comments::CommentsAt::Unchanged);
            // Their ENDPOINTS can still have moved: those ride in the packet, not the
            // blob, so an unchanged directory pointer says nothing about them. The packet
            // is already resolved, so keeping reach current here costs nothing.
            if let Some(held) =
                crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, &did).await
            {
                let fresh = crate::discover::with_reach(&held, &resolved, &now_iso);
                queue_leads(ctx, &fresh, &graph).await;
                crate::discover::record_directory(
                    &ctx.doc,
                    &ctx.blobs,
                    ctx.author_id,
                    &ctx.app_key,
                    &did,
                    fresh,
                )
                .await;
            }
            outcome.skipped += 1;
            all.push((did, records));
            continue;
        }

        match download_directory(ctx, &did, &mark.url).await {
            Ok((records, where_comments_are, blob)) => {
                // After the parse, never before: a mark written on a failed read would skip
                // this actor forever with nothing in hand.
                write_crawl_mark(ctx, &did, &mark).await;
                // What this pass learned about them as an identity, from the bytes it
                // downloaded for their endorsements. Offered, never depended on: this is
                // a second consumer of the fold's read, and it must not be able to fail it.
                let record = crate::DirectoryRecord {
                    packet: resolved.packet.clone(),
                    ..crate::discover::parse_directory(&blob, &resolved.txt, &mark.url, &now_iso)
                };
                queue_leads(ctx, &record, &graph).await;
                crate::discover::record_directory(
                    &ctx.doc,
                    &ctx.blobs,
                    ctx.author_id,
                    &ctx.app_key,
                    &did,
                    record,
                )
                .await;
                // And any invitation it carries for us: the floor under a knock that could
                // not land.
                outcome.invitations += crate::membership::take_from_directory(
                    &ctx.doc,
                    &ctx.blobs,
                    ctx.author_id,
                    &ctx.app_key,
                    &blob,
                    &ctx.asks,
                )
                .await;
                reached.insert(did.clone());
                comments_at.insert(did.clone(), where_comments_are);
                if let Some(at) = assembled_at(&blob) {
                    assembled.insert(did.clone(), at);
                }
                all.push((did, records));
            }
            Err(_) => outcome.unreachable += 1,
        }
    }
    outcome.reached = reached.len();

    for (did, records) in all {
        for record in records {
            // The actor is what verification is anchored to, so a record claiming somebody
            // else has no business in their directory.
            if record.actor != did {
                outcome.rejected += 1;
                continue;
            }
            if record.verify().is_err() {
                outcome.rejected += 1;
                continue;
            }
            if !intake.contains_key(&record.subject) {
                outcome.not_ours += 1;
                continue;
            }
            found.insert(log_key(&record), record);
        }
    }

    // The comment lane's half of the same drain. Its own collection and its own addresses,
    // so nothing above and nothing below touches what it writes.
    let (comments, commented_on, comments_reached) = crate::comments::take_in(
        ctx,
        own_did,
        &intake,
        Vec::new(),
        &comments_at,
        &assembled,
        &blocked,
        &own_channel_keys(&ctx.app_key, &settings, &own_epochs(ctx, &settings).await),
        &now_iso,
    )
    .await;
    outcome
        .turned_away
        .extend(comments.turned_away.iter().cloned());
    outcome.comments = comments;

    // Reconcile the held log against what this pass saw. `held` was listed before the
    // crawl, and nothing has written to that collection since.
    //
    // `touched` is what MOVED, marked where the move happens — a write, a withdrawal, a
    // retraction — and never seeded from `found`. `found` is everything this pass saw,
    // which always includes this identity's own endorsements, and an author's own auto-pin
    // is one of those for every post they have ever published: seeding from it re-folded
    // the whole back catalogue on every pass, reading every record behind every post to
    // conclude nothing had changed. The comment lane already marks at the write for the
    // same reason. What stands in for the lost self-healing is the crawling pass below.
    let mut touched: BTreeSet<String> = BTreeSet::new();
    // A subject somebody commented on is a subject whose published counts moved.
    touched.extend(commented_on);
    let found_keys: BTreeSet<String> = found.keys().cloned().collect();
    for rkey in &held {
        let Some(subject) = withdrawal(rkey, &found_keys, &reached) else {
            continue;
        };
        if newer_than_directory(ctx, &assembled, rkey).await {
            continue;
        }
        if crate::receipts::release(
            &ctx.doc,
            ctx.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            rkey,
        )
        .await
        .is_ok()
        {
            outcome.withdrawn += 1;
            touched.insert(subject);
        }
    }

    let receipt = crate::receipts::Receipt {
        instance: ctx.instance_id.clone(),
        at: now_iso.clone(),
        mention: false,
    };
    for (rkey, record) in &found {
        // Nothing a blocked person does is taken in while the block stands, so an unblock
        // brings back what was held when it was made and nothing from after. Here rather
        // than where records are gathered: what was read from them still stands in `found`,
        // so a record they have since taken down is withdrawn above like anybody's.
        if blocked.contains(&record.actor) {
            outcome.held_back += 1;
            continue;
        }
        let bytes = serde_json::to_vec(record).map_err(|e| format!("encode record: {e}"))?;
        // Compared before writing, inside `hold`: a pass that found the same records must
        // not rewrite them, because every write here is a change announced to every
        // instance syncing this doc.
        let wrote = crate::receipts::hold(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::ENGAGEMENT_LOG_COLLECTION,
            rkey,
            bytes,
            (record.actor != own_did).then_some(&receipt),
        )
        .await?;
        if !wrote {
            continue;
        }
        // After the write rather than before it: a write that failed returns above with
        // nothing marked, and the record not being held is what the next pass sees.
        touched.insert(record.subject.clone());
        outcome.added += 1;
    }

    // A channel whose members changed: every count in it moves, though no record behind
    // them did. After the drain, so a member who left this pass is already out.
    let mut audiences: HashMap<String, Audience> = HashMap::new();
    let mut moved_audiences: Vec<(String, String)> = Vec::new();
    for owned in &settings.my_channels {
        let Ok(audience) = audience_of(ctx, &settings, &owned.channel_id).await else {
            // The fold below reports it, and folds nothing in the channel.
            continue;
        };
        if let Audience::Members(members) = &audience {
            let fingerprint = audience_fingerprint(members);
            if read_audience_mark(ctx, &owned.channel_id).await.as_deref()
                != Some(fingerprint.as_str())
            {
                touched.extend(
                    subjects
                        .iter()
                        .filter(|(_, channel)| *channel == &owned.channel_id)
                        .map(|(subject, _)| subject.clone()),
                );
                moved_audiences.push((owned.channel_id.clone(), fingerprint));
            }
        }
        audiences.insert(owned.channel_id.clone(), audience);
    }

    // A block made or lifted: like a roster change, it moves counts without moving a
    // record, and here in every channel at once and in the person tally too.
    let block_fingerprint = blocked_fingerprint(&blocked);
    let blocks_moved = read_block_mark(ctx).await.as_deref() != Some(block_fingerprint.as_str());
    if blocks_moved {
        touched.extend(subjects.keys().cloned());
        touched.insert(own_did.to_string());
    }

    // Republish every tally that moved, and every one the doc says is owed.
    let folded = fold_step(
        ctx,
        FoldScopeIn {
            settings: &settings,
            own_did,
            subjects: &subjects,
            blocked: &blocked,
            reached: &reached,
            comments_reached: &comments_reached,
            graph: &graph,
            now_iso: &now_iso,
        },
        &mut audiences,
        touched.into_iter().map(|s| (s, None)).collect(),
        crawl,
        &mut outcome,
    )
    .await?;

    // After the fold, and only when every subject folded, so a pass that failed partway
    // leaves the old mark and the next pass folds the channel again.
    let moved_audiences = if folded.failed == 0 {
        moved_audiences
    } else {
        Vec::new()
    };
    let blocks_moved = blocks_moved && folded.failed == 0;
    for (channel_id, fingerprint) in moved_audiences {
        let _ = crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::AUDIENCE_COLLECTION,
            &channel_id,
            fingerprint.into_bytes(),
        )
        .await;
    }
    if blocks_moved {
        let _ = crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::BLOCK_MARK_COLLECTION,
            pin_derive::BLOCK_MARK_RKEY,
            block_fingerprint.into_bytes(),
        )
        .await;
    }

    // Then the floor, for the channels whose subjects this pass folded — the only ones whose
    // tallies and conversations can have moved, a fold being their one writer. A crawling
    // pass checks every owned channel, which is what makes a failed upload self-healing: the
    // fingerprint does not advance until a publish lands, so the crawl retries it. Checking
    // every channel on every pass instead read every tally and conversation of every channel
    // owned, every thirty seconds, to conclude almost always that nothing had moved.
    let seated = crate::members::seated_channels(&ctx.doc, ctx.author_id).await?;
    for owned in &settings.my_channels {
        if !crawl && !folded.channels.contains(&owned.channel_id) {
            continue;
        }
        let Some(k) = pin_crypto::channel_key_from_base64(&owned.channel_key) else {
            continue;
        };
        publish_floor(
            ctx,
            &owned.channel_id,
            &k,
            seated.contains(&owned.channel_id),
            &mut outcome,
        )
        .await;
    }

    // Posts in the channels this identity reads that name it. Local, and a channel whose
    // cached manifest has not moved is not opened, so a pass with nothing new costs a lookup
    // per channel read.
    outcome.mentions = crate::mentions::reconcile(ctx, &settings, own_did, &now_iso).await;
    // And those pointed at us from channels we do not read, which cost a read each.
    crate::mentions::take_pointers(
        ctx,
        &settings,
        own_did,
        &[],
        &blocked,
        crawl,
        &now_iso,
        &mut outcome.mentions,
    )
    .await;

    Ok(outcome)
}

/// Whether `take_knocks` has anything to do: a knock parked, or a fold the doc says is owed.
/// A doc that will not list says yes, so the call reports why.
async fn knocked_or_owed<N: crate::net::Network>(ctx: &EngagementContext<N>) -> bool {
    pin_rpc::queued(&ctx.inbox) > 0
        || crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::FOLD_DUE_COLLECTION)
            .await
            .map_or(true, |owed| !owed.is_empty())
}

/// Take what was knocked and see each knock through: hold what verifies, fold every subject a
/// knock named, publish the floors that moved, and clear each subject's mark once its fold
/// has landed.
///
/// Every lane is drained here and nowhere else, so nothing a stranger sends waits for a
/// pass that also crawls the graph. A knock is folded from the log like anything else, so
/// what it adds is counted exactly as a crawled record would be.
///
/// It also folds every subject the doc says is still owed one, whoever marked it — a fold an
/// earlier call or another instance of this identity left unfinished. So a call with nothing
/// knocked is how an instance finishes that work when it starts.
pub async fn take_knocks<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    own_did: &str,
    now_iso: String,
) -> Result<EngagementOutcome, String> {
    let owed = crate::due::outstanding(&ctx.doc, &ctx.blobs, ctx.author_id).await?;
    if owed.is_empty() && pin_rpc::queued(&ctx.inbox) == 0 {
        return Ok(EngagementOutcome {
            knocks_refused: pin_rpc::take_refused(&ctx.inbox),
            knocks_taken: true,
            ..Default::default()
        });
    }
    // Read before the drain: a failure here leaves the knocks parked for the next call,
    // where after it they would be taken with nowhere to put them.
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let subjects = own_subjects(ctx, &settings, own_did).await?;
    let intake = with_own_comments(ctx, &subjects, own_did).await;
    // A list that will not read takes nothing, leaving every count as it was published:
    // folding without it would put back somebody this identity has blocked.
    let blocked = blocked_actors(ctx, own_did).await?;
    let mut outcome = EngagementOutcome {
        knocks_taken: true,
        ..Default::default()
    };

    // Emptied whatever happens to them. A knock left parked would be re-examined every
    // pass forever, and the inbox has a ceiling it would eventually reach.
    //
    // ONE drain, split by lane. `pin-rpc` never parses a record, so both kinds arrive here
    // together; two drains over one inbox would mean whichever ran second found the other's
    // knocks already gone.
    let (invitation_knocks, knocks): (Vec<_>, Vec<_>) = pin_rpc::drain(&ctx.inbox)
        .into_iter()
        .map(|k| k.record)
        .partition(crate::membership::is_invitation_knock);
    let (request_knocks, knocks): (Vec<_>, Vec<_>) = knocks
        .into_iter()
        .partition(crate::access::is_request_knock);
    let (denial_knocks, knocks): (Vec<_>, Vec<_>) =
        knocks.into_iter().partition(crate::access::is_denial_knock);
    let knocked_denials: Vec<String> = denial_knocks
        .iter()
        .filter_map(|r| r["denial"].as_str().map(str::to_string))
        .collect();
    outcome.denials += crate::access::take_denials(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &knocked_denials,
    )
    .await;
    let (mention_knocks, knocks): (Vec<_>, Vec<_>) = knocks
        .into_iter()
        .partition(crate::mentions::is_mention_knock);
    let (moved_knocks, knocks): (Vec<_>, Vec<_>) = knocks.into_iter().partition(is_moved_knock);
    outcome.moved = take_moved(&settings, own_did, &moved_knocks, &ctx.asks);
    let (comment_knocks, knocks): (Vec<_>, Vec<_>) =
        knocks.into_iter().partition(crate::comments::is_comment);
    outcome.requests += crate::access::take_requests(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &settings,
        own_did,
        &request_knocks,
        &ctx.asks,
    )
    .await;
    let knocked_boxes: Vec<String> = invitation_knocks
        .iter()
        .filter_map(|r| r["invite"].as_str().map(str::to_string))
        .collect();
    outcome.invitations += crate::membership::take_invitations(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &knocked_boxes,
        &ctx.asks,
    )
    .await;
    // Taken with the drain, so the refusals reported cover the same window as the knocks
    // taken. These arrived while the inbox was full and were never parked, so there is
    // nothing here to process — only to report.
    outcome.knocks_refused = pin_rpc::take_refused(&ctx.inbox);

    // Each subject a knock names is marked BEFORE anything about it is written, so an
    // instance that dies between holding a record and folding its subject leaves the doc
    // saying what is left. A knock that turns out not to verify costs one fold of a subject
    // that did not move.
    // Marks already owed are added by the fold step itself.
    drop(owed);
    let mut due: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
    for knock in knocks.iter().chain(&comment_knocks) {
        let Some(subject) = knock["subject"].as_str() else {
            continue;
        };
        if !subjects.contains_key(subject) {
            continue;
        }
        let mark =
            crate::due::mark(&ctx.doc, ctx.author_id, subject, &now_iso, &ctx.instance_id).await?;
        due.insert(subject.to_string(), Some(mark));
    }

    let receipt = crate::receipts::Receipt {
        instance: ctx.instance_id.clone(),
        at: now_iso.clone(),
        mention: false,
    };
    // Channels a member left: every count in one moves, though no record behind it did.
    let mut left: BTreeSet<String> = BTreeSet::new();
    for knock in knocks {
        match classify_knock(knock) {
            Some(Knocked::Endorse(record)) => {
                let key = log_key(&record);
                let held_at = held_created_at(ctx, &key).await;
                match knock_verdict(&record, &intake, false, held_at.as_deref()) {
                    KnockVerdict::Accept => {
                        outcome.knocked += 1;
                        // Nothing a blocked person does is taken in while the block stands,
                        // so an unblock brings back what was held when it was made.
                        if blocked.contains(&record.actor) {
                            outcome.held_back += 1;
                            continue;
                        }
                        let bytes = serde_json::to_vec(&record)
                            .map_err(|e| format!("encode record: {e}"))?;
                        if crate::receipts::hold(
                            &ctx.doc,
                            &ctx.blobs,
                            ctx.author_id,
                            pin_derive::ENGAGEMENT_LOG_COLLECTION,
                            &key,
                            bytes,
                            (record.actor != own_did).then_some(&receipt),
                        )
                        .await?
                        {
                            outcome.added += 1;
                        }
                    }
                    KnockVerdict::Rejected => {
                        outcome.knocks_rejected += 1;
                        outcome.turned_away.push(turned_away(
                            "knock",
                            "rejected",
                            &record.kind,
                            &record.subject,
                            &record.actor,
                            record.verify().err().map(|e| e.to_string()),
                        ));
                    }
                    KnockVerdict::NotOurs => {
                        outcome.knocks_not_ours += 1;
                        outcome.turned_away.push(turned_away(
                            "knock",
                            "not ours",
                            &record.kind,
                            &record.subject,
                            &record.actor,
                            None,
                        ));
                    }
                    KnockVerdict::Stale => outcome.stale_knocks += 1,
                }
            }
            Some(Knocked::Retract(record)) => {
                let key = retraction_log_key(&record);
                let held_at = held_created_at(ctx, &key).await;
                match retraction_verdict(&record, &intake, false, held_at.as_deref()) {
                    RetractionVerdict::Accept => {
                        // A failed delete leaves the record held and the count high, and
                        // there is nothing here to retry with: the sender's mark went when
                        // the knock landed. The crawl is the backstop where there is one,
                        // and out of graph there isn't — so it is counted as ignored rather
                        // than applied, which is at least an honest number.
                        let released = crate::receipts::release(
                            &ctx.doc,
                            ctx.author_id,
                            pin_derive::ENGAGEMENT_LOG_COLLECTION,
                            &key,
                        )
                        .await;
                        if let Err(e) = &released {
                            outcome.problems.push(problem(
                                &record.subject,
                                "release a withdrawn record",
                                e,
                            ));
                        }
                        if released.is_ok() {
                            outcome.retractions_applied += 1;
                            if leaves_members_channel(&record, &settings) {
                                match crate::members::remove(
                                    &ctx.doc,
                                    &ctx.blobs,
                                    ctx.author_id,
                                    &record.subject,
                                    &record.actor,
                                    &now_iso,
                                    &ctx.asks,
                                )
                                .await
                                {
                                    Ok(removed) => {
                                        outcome.members_left += removed.min(1);
                                        if removed > 0 {
                                            left.insert(record.subject.clone());
                                        }
                                    }
                                    Err(e) => outcome.problems.push(problem(
                                        &record.subject,
                                        "remove a member who left",
                                        &e,
                                    )),
                                }
                            }
                        } else {
                            outcome.retractions_ignored += 1;
                        }
                    }
                    RetractionVerdict::Rejected => {
                        outcome.retractions_rejected += 1;
                        outcome.turned_away.push(turned_away(
                            "withdrawal",
                            "rejected",
                            &record.kind,
                            &record.subject,
                            &record.actor,
                            record.verify().err().map(|e| e.to_string()),
                        ));
                    }
                    RetractionVerdict::NotOurs => {
                        outcome.retractions_not_ours += 1;
                        outcome.turned_away.push(turned_away(
                            "withdrawal",
                            "not ours",
                            &record.kind,
                            &record.subject,
                            &record.actor,
                            None,
                        ));
                    }
                    RetractionVerdict::Nothing | RetractionVerdict::Stale => {
                        outcome.retractions_ignored += 1
                    }
                }
            }
            // A payload that is neither. Counted with the knocks because that is what it
            // arrived as, and there is no telling which of the two it was trying to be.
            None => {
                outcome.knocks_rejected += 1;
                outcome
                    .turned_away
                    .push("knock rejected: neither an endorsement nor a withdrawal".to_string());
            }
        }
    }

    for channel_id in &left {
        for (subject, channel) in &subjects {
            if channel != channel_id || due.contains_key(subject) {
                continue;
            }
            let mark =
                crate::due::mark(&ctx.doc, ctx.author_id, subject, &now_iso, &ctx.instance_id)
                    .await?;
            due.insert(subject.clone(), Some(mark));
        }
    }

    // Knocked comments, with no directory read: nothing here can be withdrawn by absence.
    let (comments, _, comments_reached) = crate::comments::take_in(
        ctx,
        own_did,
        &intake,
        comment_knocks,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &blocked,
        &own_channel_keys(&ctx.app_key, &settings, &own_epochs(ctx, &settings).await),
        &now_iso,
    )
    .await;
    outcome
        .turned_away
        .extend(comments.turned_away.iter().cloned());
    outcome.comments = comments;

    // Pointers to posts in channels this identity does not read, each checked as it lands.
    crate::mentions::take_pointers(
        ctx,
        &settings,
        own_did,
        &mention_knocks,
        &blocked,
        false,
        &now_iso,
        &mut outcome.mentions,
    )
    .await;

    let graph = {
        let mut g = graph_actors(&settings);
        g.insert(own_did.to_string());
        g
    };
    // Nobody's directory was read, so no retention check is stamped: each tally carries
    // forward the one it had.
    let reached = BTreeSet::new();
    let mut audiences: HashMap<String, Audience> = HashMap::new();
    let folded = fold_step(
        ctx,
        FoldScopeIn {
            settings: &settings,
            own_did,
            subjects: &subjects,
            blocked: &blocked,
            reached: &reached,
            comments_reached: &comments_reached,
            graph: &graph,
            now_iso: &now_iso,
        },
        &mut audiences,
        due,
        false,
        &mut outcome,
    )
    .await?;

    // The floor is left to the floor lane: its uploads take seconds each, and the next knock
    // should not wait behind them. A floor this process dies before uploading is caught by the
    // next crawl, which checks every owned channel's.
    outcome.floors_due = folded
        .channels
        .into_iter()
        .filter(|c| owned_channel_key(&settings, c).is_some())
        .collect();

    Ok(outcome)
}

/// Upload the floor of each owned channel in `channels`: the floor lane's work, for the
/// channels a knock's folds moved.
pub async fn publish_floors<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channels: &BTreeSet<String>,
) -> Result<EngagementOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let seated = crate::members::seated_channels(&ctx.doc, ctx.author_id).await?;
    let mut outcome = EngagementOutcome {
        floor_lane: true,
        ..Default::default()
    };
    for channel_id in channels {
        let Some(k) = owned_channel_key(&settings, channel_id) else {
            continue;
        };
        publish_floor(
            ctx,
            channel_id,
            &k,
            seated.contains(channel_id),
            &mut outcome,
        )
        .await;
    }
    Ok(outcome)
}

/// Publish a channel's floor — its member tree when anyone has been seated in it, then its
/// conversations and its tallies — onto Sia behind their pointers. Each is fingerprinted, so
/// a channel whose floor has not moved uploads nothing.
async fn publish_floor<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    k: &[u8; 32],
    seated: bool,
    outcome: &mut EngagementOutcome,
) {
    let who = format!(
        "floor ({}) {}",
        if outcome.floor_lane {
            "floor lane"
        } else if outcome.knocks_taken {
            "knocks"
        } else {
            "pass"
        },
        channel_id.chars().take(8).collect::<String>()
    );
    let _held = ctx.floor_lock.hold(&who).await;
    let started = n0_future::time::Instant::now();
    let mut steps: Vec<(&str, Duration)> = Vec::new();
    let mut step = n0_future::time::Instant::now();
    outcome.floors += 1;
    // The member tree first, for a channel anyone has been seated in: somebody just seated is
    // waiting on it for their key, where the counts and conversations below can wait the
    // seconds their uploads take. On the same terms: an unchanged tree uploads nothing.
    if seated {
        let sink = crate::members::LiveMembersSink::new(ctx.sia.clone());
        match crate::members::publish_members(
            &sink,
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &ctx.app_key,
            channel_id,
            k,
        )
        .await
        {
            Ok(done) => {
                outcome.members_published += done.uploaded;
                if done.repointed {
                    outcome.members_pointed.push(
                        see_pointer_through(ctx, &sink, channel_id, k, &POINTER_RETRY_WAITS).await,
                    );
                }
            }
            Err(e) => {
                outcome.members_failed += 1;
                outcome
                    .problems
                    .push(problem(channel_id, "member tree", &e));
            }
        }
        steps.push(("member tree", step.elapsed()));
        step = n0_future::time::Instant::now();
    }
    match publish_channel_conversations(ctx, channel_id, k).await {
        Ok(true) => outcome.comments.published_floor += 1,
        Ok(false) => {}
        Err(e) => {
            outcome.comments.floor_failed += 1;
            outcome
                .problems
                .push(problem(channel_id, "conversations floor", &e));
        }
    }
    steps.push(("conversations", step.elapsed()));
    step = n0_future::time::Instant::now();
    match publish_channel_tallies(ctx, channel_id, k).await {
        Ok(true) => outcome.published += 1,
        Ok(false) => {}
        Err(e) => {
            outcome.publish_failed += 1;
            outcome
                .problems
                .push(problem(channel_id, "tallies floor", &e));
        }
    }
    steps.push(("tallies", step.elapsed()));
    // A floor holds the lock every other floor waits on, so one that runs long says where
    // the time went.
    if started.elapsed() >= FOLD_WAIT_SAID {
        log::warn!(
            "curator {who}: took {}s ({})",
            started.elapsed().as_secs(),
            steps
                .iter()
                .map(|(what, took)| format!("{what} {}s", took.as_secs()))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
}

/// The pass-wide inputs a fold step reads, before the logs are listed.
#[derive(Clone, Copy)]
struct FoldScopeIn<'a> {
    settings: &'a SettingsView,
    own_did: &'a str,
    subjects: &'a SubjectTable,
    blocked: &'a BTreeSet<String>,
    reached: &'a BTreeSet<String>,
    comments_reached: &'a BTreeSet<String>,
    graph: &'a BTreeSet<String>,
    now_iso: &'a str,
}

/// What a fold step did: the channels whose subjects folded, and how many would not.
struct Folded {
    channels: BTreeSet<String>,
    failed: usize,
}

/// Fold `due` — subjects with the mark that names each, when one was written — and every
/// subject the doc says is owed a fold, then clear each mark whose fold landed.
///
/// The one place a tally is folded, whoever asked: a pass for what it moved, a knock for
/// what it named. The logs are listed HERE, after whatever wrote to them and once for the
/// whole step, so every subject folds from the log as of one moment and a record written
/// before the step is in the set its subject is folded from. A listing that will not read
/// folds nothing and leaves every mark: folding from an empty one would publish every count
/// as zero.
///
/// `everything` folds every subject either log holds a record for — the self-healing a
/// crawling pass gives. A pass can fail between writing a record and folding its subject,
/// and the next one finds that record unchanged and moves nothing, so without it the tally
/// would wait for something unrelated to move. Taken from the logs rather than from what a
/// pass saw, so a subject whose only records were knocked in by strangers, whom no crawl
/// reads, is healed too.
///
/// A subject that will not fold keeps its mark and does not hold up the others.
async fn fold_step<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    scope: FoldScopeIn<'_>,
    audiences: &mut HashMap<String, Audience>,
    mut due: BTreeMap<String, Option<Vec<u8>>>,
    everything: bool,
    outcome: &mut EngagementOutcome,
) -> Result<Folded, String> {
    let _held = ctx
        .fold_lock
        .hold(if outcome.knocks_taken {
            "knocks"
        } else {
            "engagement"
        })
        .await;
    // Subjects only a mark asked for, so a report can say what was finished for somebody else.
    let mut owed_only: BTreeSet<String> = BTreeSet::new();
    for owed in crate::due::outstanding(&ctx.doc, &ctx.blobs, ctx.author_id).await? {
        if !due.contains_key(&owed.subject) {
            owed_only.insert(owed.subject.clone());
        }
        let mark = due.entry(owed.subject).or_insert(None);
        if mark.is_none() {
            *mark = owed.mark;
        }
    }
    let log_rkeys = crate::list_rkeys(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENGAGEMENT_LOG_COLLECTION,
    )
    .await?;
    let comment_rkeys =
        crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::COMMENT_LOG_COLLECTION).await?;
    if everything {
        let held = log_rkeys
            .iter()
            .filter_map(|k| pin_derive::parse_engagement_log_rkey(k))
            .map(|(subject, _, _)| subject.to_string())
            .chain(
                comment_rkeys
                    .iter()
                    .filter_map(|k| pin_derive::parse_comment_log_rkey(k))
                    .map(|(subject, _, _)| subject.to_string()),
            );
        for subject in held {
            due.entry(subject).or_insert(None);
        }
    }

    let fold_scope = FoldScope {
        settings: scope.settings,
        own_did: scope.own_did,
        subjects: scope.subjects,
        log_rkeys: &log_rkeys,
        comment_rkeys: &comment_rkeys,
        blocked: scope.blocked,
        reached: scope.reached,
        comments_reached: scope.comments_reached,
        graph: scope.graph,
        now_iso: scope.now_iso,
    };
    let mut done = Folded {
        channels: BTreeSet::new(),
        failed: 0,
    };
    let mut landed: Vec<(&String, &Option<Vec<u8>>)> = Vec::new();
    for (subject, mark) in &due {
        match fold_subject(ctx, &fold_scope, audiences, subject, outcome).await {
            Ok(()) => {
                landed.push((subject, mark));
                if owed_only.contains(subject) {
                    outcome.owed += 1;
                }
                if let Some(channel_id) = scope.subjects.get(subject) {
                    done.channels.insert(channel_id.clone());
                }
            }
            Err(e) => {
                done.failed += 1;
                if mark.is_some() {
                    outcome.owed_left += 1;
                }
                outcome.problems.push(problem(subject, "fold", &e));
            }
        }
    }
    for (subject, mark) in landed {
        if let Some(mark) = mark {
            crate::due::clear(&ctx.doc, &ctx.blobs, ctx.author_id, subject, mark).await?;
        }
    }
    Ok(done)
}

/// What every subject folded in one pass reads, gathered once for the pass.
#[derive(Clone, Copy)]
struct FoldScope<'a> {
    settings: &'a SettingsView,
    own_did: &'a str,
    /// The subjects this identity folds, each to the channel whose doc carries its tally.
    subjects: &'a SubjectTable,
    /// Both logs as listed after every write of the pass, so each subject folds from the
    /// same moment.
    log_rkeys: &'a [String],
    comment_rkeys: &'a [String],
    blocked: &'a BTreeSet<String>,
    /// Actors whose directory, and whose comments, this pass actually read.
    reached: &'a BTreeSet<String>,
    comments_reached: &'a BTreeSet<String>,
    graph: &'a BTreeSet<String>,
    now_iso: &'a str,
}

/// Fold one subject from the logs and publish what moved: its tally and conversation into
/// the channel doc, and the caches this identity's own screens read. This identity's own did
/// folds its person tally instead. `audiences` caches each channel's roster across the
/// subjects of one pass.
async fn fold_subject<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    scope: &FoldScope<'_>,
    audiences: &mut HashMap<String, Audience>,
    subject: &str,
    outcome: &mut EngagementOutcome,
) -> Result<(), String> {
    let FoldScope {
        settings,
        own_did,
        subjects,
        log_rkeys,
        comment_rkeys,
        blocked,
        reached,
        comments_reached,
        graph,
        now_iso,
    } = *scope;
    if subject == own_did {
        outcome.folded += 1;
        fold_person(
            ctx, &log_rkeys, own_did, &blocked, &reached, &now_iso, outcome,
        )
        .await?;
        return Ok(());
    }
    let Some(channel_id) = subjects.get(subject) else {
        return Ok(());
    };
    outcome.folded += 1;
    // From the LOG, not from what this pass happened to see.
    //
    // `found` is one pass's observations: this identity's own endorsements, the actors
    // it crawled, and whatever was knocked through. A knocked record is in there for
    // exactly the pass it arrived on — its actor is outside the graph by definition, so
    // no later crawl reloads it — and folding from `found` therefore counted it once
    // and then quietly un-counted it on the next pass. The number appeared and vanished
    // while the record sat in the log the whole time.
    //
    // The log IS the backing set a count asserts, so it is what a count is folded from.
    // `found` keeps its job of deciding what the log should say; it just stops standing
    // in for the log afterwards.
    let audience = match audiences.get(channel_id) {
        Some(audience) => audience.clone(),
        None => match audience_of(ctx, &settings, channel_id).await {
            Ok(audience) => {
                audiences.insert(channel_id.clone(), audience.clone());
                audience
            }
            // A roster that will not read could be hiding a removal, so this subject's
            // count stands as it was rather than being folded from a set that might
            // include somebody no longer in it.
            Err(e) => {
                outcome.problems.push(problem(channel_id, "roster", &e));
                return Ok(());
            }
        },
    };
    let gestures: Vec<Endorsement> = log_records_for(ctx, &log_rkeys, subject)
        .await
        .into_iter()
        .filter(|r| audience.admits(&r.actor, own_did) && !blocked.contains(&r.actor))
        .collect();
    // Comments are counted by the same fold: `kind` drives it, so a `comment` tally
    // appears beside the others with its own set and its own root, and a row reads one
    // record for every number it shows.
    // Asked before the cap, so the same set answers both: what is published is what is
    // counted, and a tally claiming more than its conversation shows would be a number
    // whose backing set the holder had in part chosen not to produce.
    let (blocked_held, held): (Vec<Endorsement>, Vec<Endorsement>) =
        crate::comments::held_for(ctx, &comment_rkeys, subject)
            .await
            .into_iter()
            .filter(|c| audience.admits(&c.actor, own_did))
            .partition(|c| blocked.contains(&c.actor));
    // A blocked person's comment leaves the conversation and the count, and a placeholder
    // stands where it was, so the replies under it can still be reached.
    let withheld = withheld_in_place(&blocked_held);
    let before = held.len();
    let allowed: Vec<Endorsement> = held
        .into_iter()
        .filter(|c| crate::comments::publishes(ctx.comment_policy, c, &graph))
        .collect();
    outcome.comments.withheld += before - allowed.len();

    let (commented, dropped) = pin_engagement::newest_comments(allowed);
    outcome.comments.dropped += dropped;

    let channel_doc = open_channel_doc(ctx, channel_id).await?;
    let Some(k) = owned_channel_key(&settings, channel_id) else {
        return Ok(());
    };
    let Ok(sealing) = crate::channel_sealing(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &settings,
        &k,
    )
    .await
    else {
        return Ok(());
    };
    let sealing = crate::doc_sealing(sealing);
    if gestures.is_empty() && commented.is_empty() && withheld.is_empty() {
        // Nothing endorses it any more. The tally goes rather than sitting at zero:
        // a reader treats an absent tally and a zero one the same, and one fewer
        // record is one fewer thing to sync.
        let _ = channel_doc.del(ctx.author_id, tally_key(subject)).await;
        let _ = channel_doc
            .del(ctx.author_id, conversation_key(subject))
            .await;
        crate::clear_cached_tally(&ctx.doc, ctx.author_id, channel_id, subject).await;
        crate::clear_cached_thread(&ctx.doc, ctx.author_id, channel_id, subject).await;
        outcome.cleared += 1;
        return Ok(());
    }

    // Stamped as retention-checked only when EVERY actor behind this subject was read
    // this pass. Otherwise the previous stamp is carried forward, so a stale check
    // reads as stale rather than being presented as fresh.
    //
    // An actor confirmed by pointer counts as read, and that is the point rather than a
    // shortcut: byte-identical bytes are a STRONGER proof their endorsements still stand
    // than downloading and re-parsing would be. So retention stops being the thing that
    // makes a pass expensive.
    // What this channel already publishes for the subject. Read once and used
    // twice — for the stamp to carry forward, and below for whether publishing again
    // would say anything new.
    let published_tally = read_tally(ctx, &channel_doc, &sealing, subject).await;
    let all_reached = all_confirmed(&gestures, &reached, &commented, &comments_reached);
    let retention = if all_reached {
        Some(now_iso.to_string())
    } else {
        retention_of(published_tally.as_ref())
    };

    let records: Vec<Endorsement> = gestures
        .into_iter()
        .chain(commented.iter().cloned())
        .collect();
    let mut aggregate = pin_engagement::fold(&records, retention, now_iso.to_string())?;
    // A private channel's own follows are its members, and its members are the only
    // ones who read its tallies, so the whole set is published for them to see each
    // other and check the count against.
    if subject == channel_id && matches!(audience, Audience::Members(_)) {
        pin_engagement::publish_set(&mut aggregate, pin_engagement::KIND_FOLLOW, &records);
    }
    // Published only when what it ASSERTS moved — the gate `cache_tally` below
    // already has, on the entry it caches. `fold` stamps `updated_at` with the time
    // it ran, so these bytes differ on every pass whether a count moved or not, and
    // this entry replicates to every subscriber of the channel.
    //
    // Gated on substance alone, with no `tally_is_older` beside it. That guard exists
    // where a record has two feeders arriving at different distances from the source;
    // this IS the source.
    if !crate::cache_is_current(published_tally.as_ref(), &aggregate) {
        let bytes = crate::seal_doc_value(&sealing, &aggregate)
            .map_err(|e| format!("encode tally: {e}"))?;
        channel_doc
            .set_bytes(ctx.author_id, tally_key(subject), bytes)
            .await
            .map_err(|e| format!("write tally {subject}: {e}"))?;
        outcome.tallies += 1;
    }
    // And where this identity's own screens read it. Free here — the fold is already
    // in hand — where a screen reaching the channel doc for it would have to hold that
    // replica, which for a channel you own means deriving a namespace the UI has no
    // other reason to know.
    crate::cache_tally(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        channel_id,
        subject,
        &aggregate,
    )
    .await;

    // The words, in their own entry. An empty conversation is a deletion rather than an
    // empty list, for the reason an empty tally is: a reader treats absent and empty the
    // same, and a subject with likes and no comments should not sync one.
    if commented.is_empty() && withheld.is_empty() {
        let _ = channel_doc
            .del(ctx.author_id, conversation_key(subject))
            .await;
        crate::clear_cached_thread(&ctx.doc, ctx.author_id, channel_id, subject).await;
    } else {
        let conversation = pin_engagement::Conversation {
            comments: commented,
            updated_at: now_iso.to_string(),
            withheld,
        };
        // The same gate for the same reason: `updated_at` is stamped per pass, so
        // the bytes move whether the conversation did or not. The comments are signed
        // records, so comparing them IS the set comparison — a conversation still
        // carries its set where a tally has folded one down to a number.
        let published = read_conversation(ctx, &channel_doc, &sealing, subject).await;
        if !crate::thread_is_current(published.as_ref(), &conversation) {
            let bytes = crate::seal_doc_value(&sealing, &conversation)
                .map_err(|e| format!("encode conversation: {e}"))?;
            channel_doc
                .set_bytes(ctx.author_id, conversation_key(subject), bytes)
                .await
                .map_err(|e| format!("publish conversation: {e}"))?;
            outcome.comments.published += 1;
        }
        crate::cache_thread(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            channel_id,
            subject,
            &conversation,
            &ctx.asks,
        )
        .await;
    }
    Ok(())
}

/// Whether every record behind one subject had its actor confirmed this pass.
///
/// Per lane, because the two are read from different blobs: an actor whose directory was
/// confirmed may still have had their comments download fail, and one set standing in for
/// both would stamp a retention check that never ran. That field is published to say how
/// stale the check is, so overstating it is the one thing it must not do.
fn all_confirmed(
    gestures: &[Endorsement],
    reached: &BTreeSet<String>,
    commented: &[Endorsement],
    comments_reached: &BTreeSet<String>,
) -> bool {
    gestures.iter().all(|r| reached.contains(&r.actor))
        && commented
            .iter()
            .all(|r| comments_reached.contains(&r.actor))
}

/// Whether a held record should be withdrawn, and the subject whose tally then moves.
///
/// A record goes only when its actor was READ this pass and no longer says it. Absence from
/// an actor we couldn't reach means nothing — that is the difference between a withdrawal
/// and a bad network, and conflating them would empty a count for the duration of an outage.
/// Deletion by absence is the mistake this codebase has already made twice.
fn withdrawal(rkey: &str, found: &BTreeSet<String>, reached: &BTreeSet<String>) -> Option<String> {
    let (subject, _, actor) = pin_derive::parse_engagement_log_rkey(rkey)?;
    if found.contains(rkey) {
        return None;
    }
    if !reached.contains(actor) {
        return None;
    }
    Some(subject.to_string())
}

/// Whether the held record at a log key was made after the directory its actor was read from
/// this pass, so its absence there is no withdrawal. False when this pass downloaded no
/// directory for them, or when the record's time is unknown.
async fn newer_than_directory<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    assembled: &BTreeMap<String, String>,
    rkey: &str,
) -> bool {
    let Some((_, _, actor)) = pin_derive::parse_engagement_log_rkey(rkey) else {
        return false;
    };
    let Some(assembled) = assembled.get(actor) else {
        return false;
    };
    held_created_at(ctx, rkey)
        .await
        .is_some_and(|created| predates(assembled, &created))
}

/// When a directory says it was assembled: its `updatedAt`, which the actor's identity pass
/// stamps each time it puts the directory together.
pub(crate) fn assembled_at(directory: &serde_json::Value) -> Option<String> {
    directory
        .get("updatedAt")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Whether a directory assembled at `assembled` was put together no later than a record
/// made at `created`, so the record missing from it says nothing.
///
/// An actor's gesture is knocked at once, while the directory carrying it waits for their
/// identity pass to republish; a crawl landing in between would read the absence as a
/// withdrawal. Both times are the actor's own, so there is no skew between machines, and a
/// false one only stops the crawl withdrawing that actor's own record. A time that will not
/// parse decides nothing, and the read withdraws as it always did.
pub(crate) fn predates(assembled: &str, created: &str) -> bool {
    let millis = |iso: &str| {
        chrono::DateTime::parse_from_rfc3339(iso)
            .ok()
            .map(|d| d.timestamp_millis())
    };
    match (millis(assembled), millis(created)) {
        (Some(assembled), Some(created)) => assembled <= created,
        _ => false,
    }
}

/// One subject's published tally, or `None` when it publishes none.
///
/// Read author-agnostically, the way a subscriber reads a channel doc: only the author can
/// write to that namespace, so any entry at this key is ours.
pub(crate) async fn read_tally<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_doc: &Doc,
    sealing: &pin_channel::Sealing<'_>,
    subject: &str,
) -> Option<Aggregate> {
    let entry = channel_doc
        .get_one(iroh_docs::store::Query::single_latest_per_key().key_exact(tally_key(subject)))
        .await
        .ok()??;
    let bytes = ctx.blobs.get_bytes(entry.content_hash()).await.ok()?;
    crate::open_own_doc_value(&ctx.app_key, sealing.channel_key, &bytes)
}

/// The retention time a published tally claims, if any.
///
/// Takes the tally rather than reading one: the caller needs the same record to decide
/// whether its own fold differs from what is published, and two reads of one entry per
/// subject per pass is the cost this pass is trying to stop paying.
fn retention_of(held: Option<&Aggregate>) -> Option<String> {
    // Any kind's stamp will do: they are written together, so they agree.
    held?
        .kinds
        .values()
        .find_map(|t| t.retention_checked_at.clone())
}

/// The conversation a subject already publishes, if any. `read_tally`'s shape, for the
/// entry beside it.
pub(crate) async fn read_conversation<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_doc: &Doc,
    sealing: &pin_channel::Sealing<'_>,
    subject: &str,
) -> Option<pin_engagement::Conversation> {
    let entry = channel_doc
        .get_one(
            iroh_docs::store::Query::single_latest_per_key().key_exact(conversation_key(subject)),
        )
        .await
        .ok()??;
    let bytes = ctx.blobs.get_bytes(entry.content_hash()).await.ok()?;
    crate::open_own_doc_value(&ctx.app_key, sealing.channel_key, &bytes)
}

// --- the floor rung ---------------------------------------------------------------

/// Every tally a channel currently publishes, read back out of its own replica.
///
/// Read from the doc rather than re-folded from this pass's records, and the difference
/// bites: an actor we couldn't reach contributes nothing to `found`, so folding from it
/// would under-count for the duration of an outage — the very failure the withdrawal
/// guard exists to prevent. The doc holds what was last written for EVERY subject,
/// including ones this pass never touched, so the floor and the replica say the same
/// thing by construction rather than by two folds agreeing.
async fn read_tallies<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_doc: &Doc,
    sealing: &pin_channel::Sealing<'_>,
) -> Result<BTreeMap<String, Aggregate>, String> {
    let subjects = crate::list_rkeys(
        channel_doc,
        ctx.author_id,
        pin_derive::ENGAGEMENT_COLLECTION,
    )
    .await?;
    let mut map = BTreeMap::new();
    for subject in subjects {
        if let Some(tally) = read_tally(ctx, channel_doc, sealing, &subject).await {
            map.insert(subject, tally);
        }
    }
    Ok(map)
}

/// Every conversation a channel currently publishes, read back out of its own replica.
///
/// From the doc rather than re-gathered, for the reason `read_tallies` gives: the doc holds
/// what was last written for every subject, including ones this pass never touched, so the
/// floor and the replica agree by construction instead of by two gathers agreeing.
async fn read_conversations<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_doc: &Doc,
    sealing: &pin_channel::Sealing<'_>,
) -> Result<BTreeMap<String, pin_engagement::Conversation>, String> {
    let subjects = crate::list_rkeys(
        channel_doc,
        ctx.author_id,
        pin_derive::CONVERSATION_COLLECTION,
    )
    .await?;
    let mut map = BTreeMap::new();
    for subject in subjects {
        let Ok(Some(entry)) = channel_doc
            .get_one(
                iroh_docs::store::Query::single_latest_per_key()
                    .key_exact(conversation_key(&subject)),
            )
            .await
        else {
            continue;
        };
        let Ok(bytes) = ctx.blobs.get_bytes(entry.content_hash()).await else {
            continue;
        };
        if let Some(conversation) = crate::open_own_doc_value::<pin_engagement::Conversation>(
            &ctx.app_key,
            sealing.channel_key,
            &bytes,
        ) {
            map.insert(subject, conversation);
        }
    }
    Ok(map)
}

/// A fingerprint of what a channel's conversations SAY, ignoring when they were said to.
///
/// Over the signatures, because a signature covers the body — so it identifies a comment's
/// content exactly, and two passes that read the same records fingerprint the same however
/// often `updatedAt` moves. Fingerprinting the map verbatim would mint a fresh Sia object
/// every cadence for every channel anyone has ever commented on.
fn conversation_substance(
    map: &BTreeMap<String, pin_engagement::Conversation>,
) -> Result<String, String> {
    let stripped: BTreeMap<&str, Vec<&str>> = map
        .iter()
        .map(|(subject, conversation)| {
            (
                subject.as_str(),
                conversation
                    .comments
                    .iter()
                    .map(|c| c.sig.as_str())
                    // Placeholders too, or a comment withheld would never reach the floor.
                    .chain(conversation.withheld.iter().map(|w| w.id.as_str()))
                    .collect(),
            )
        })
        .collect();
    let json = serde_json::to_string(&stripped).map_err(|e| format!("fingerprint: {e}"))?;
    Ok(pin_crypto::content_hash(json.as_bytes()))
}

/// Publish one channel's conversations where anyone holding its key can read them.
///
/// The words' floor, and the same shape the counts' is: fingerprinted on substance, keep-2
/// on reclaim, and self-gating so calling it when nothing moved costs one local read.
pub async fn publish_channel_conversations<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    channel_key: &[u8; 32],
) -> Result<bool, String> {
    let settings = crate::read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let sealing = crate::channel_sealing(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &settings,
        channel_key,
    )
    .await?;
    let channel_doc = open_channel_doc(ctx, channel_id).await?;
    let map = read_conversations(ctx, &channel_doc, &crate::doc_sealing(sealing)).await?;

    let rkey = pin_derive::published_conversation_rkey(channel_id);
    let published_key = pin_derive::published_key(&ctx.app_key);
    let previous =
        crate::read_published(&ctx.doc, &ctx.blobs, ctx.author_id, &published_key, &rkey).await;
    if map.is_empty() && previous.is_none() {
        return Ok(false);
    }

    let fingerprint = pin_channel::fingerprint(&sealing, &conversation_substance(&map)?);
    if previous.as_ref().and_then(|p| p.fp.as_deref()) == Some(fingerprint.as_str()) {
        return Ok(false);
    }

    let json = serde_json::to_string(&map).map_err(|e| format!("encode conversations: {e}"))?;
    let published = pin_channel::publish_conversations(&ctx.sia, &sealing, &json).await?;

    crate::write_published(
        &ctx.doc,
        ctx.author_id,
        &published_key,
        &rkey,
        &crate::PublishedState {
            id: published.object_id.clone(),
            url: Some(published.item_url),
            older_id: previous.as_ref().map(|p| p.id.clone()),
            fp: Some(fingerprint),
        },
    )
    .await;

    // Keep-2, as the manifest and the tallies do: a pointer takes seconds to propagate, so
    // the generation just superseded may still be what a reader mid-resolve is holding.
    if let Some(old) = reclaimable(previous.as_ref(), &published.object_id) {
        crate::reclaim(&ctx.sia, vec![old], "conversations").await;
    }
    // The first publish: the manifest is what tells a reader there is a pointer to read, so
    // it is committed again, and the commit sets `conversations` from the state just written.
    // Logged rather than failed: the conversations are up, and the flag arrives with the
    // channel's next commit if not now.
    if previous.is_none() {
        if let Err(e) = recommit_own_manifest(ctx, channel_id, channel_key).await {
            log::warn!("curator engagement: {channel_id}: manifest not recommitted: {e}");
        }
    }
    Ok(true)
}

/// Commit an owned channel's manifest again as the doc holds it, through the one commit.
async fn recommit_own_manifest<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    channel_key: &[u8; 32],
) -> Result<(), String> {
    let raw = crate::read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        channel_id,
    )
    .await?
    .ok_or("no manifest held")?;
    let blob = String::from_utf8(raw).map_err(|_| "manifest is not text")?;
    let (json, _) = pin_channel::open_as_author(
        &ctx.app_key,
        channel_key,
        &blob,
        pin_channel::Kind::Manifest,
    )?;
    let json = String::from_utf8(json).map_err(|_| "manifest is not text")?;
    let own = crate::own_manifest::OwnManifestContext {
        doc: ctx.doc.clone(),
        blobs: ctx.blobs.clone(),
        author_id: ctx.author_id,
        app_key: ctx.app_key,
        sia: ctx.sia.clone(),
        asks: ctx.asks.clone(),
    };
    crate::own_manifest::commit_own_manifest(&own, channel_key, &json).await?;
    Ok(())
}

/// A fingerprint of what a channel's tallies assert.
///
/// Fingerprinting the map verbatim would mint a fresh Sia object every cadence for every
/// channel anyone has ever endorsed, since the volatile fields move on every pass.
fn substance(map: &BTreeMap<String, Aggregate>) -> Result<String, String> {
    let stripped: BTreeMap<&str, BTreeMap<&str, (usize, &str)>> = map
        .iter()
        .map(|(subject, aggregate)| (subject.as_str(), crate::asserted(aggregate)))
        .collect();
    let json = serde_json::to_string(&stripped).map_err(|e| format!("fingerprint: {e}"))?;
    Ok(pin_crypto::content_hash(json.as_bytes()))
}

/// Publish one channel's tallies where anyone holding its key can read them.
///
/// This is engagement's floor. A tally also lives in the channel's iroh-docs replica and
/// arrives there within seconds — but that reaches only live subscribers, and everyone
/// who can read a channel holds K while most of them hold no replica: someone opening a
/// pasted subscribe URL, someone browsing a public channel from a directory, a
/// subscriber whose author is asleep. Derived state has to travel the same road as
/// authored state or it reaches a fraction of its audience.
///
/// Public and self-gating on purpose. A knock landing between passes should be able to
/// push the floor forward without waiting for the next crawl, and calling this when
/// nothing moved costs one local read.
///
/// Returns whether anything was uploaded.
pub async fn publish_channel_tallies<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    channel_key: &[u8; 32],
) -> Result<bool, String> {
    let settings = crate::read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let sealing = crate::channel_sealing(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &settings,
        channel_key,
    )
    .await?;
    let channel_doc = open_channel_doc(ctx, channel_id).await?;
    let map = read_tallies(ctx, &channel_doc, &crate::doc_sealing(sealing)).await?;

    let rkey = pin_derive::published_engagement_rkey(channel_id);
    let published_key = pin_derive::published_key(&ctx.app_key);
    let previous =
        crate::read_published(&ctx.doc, &ctx.blobs, ctx.author_id, &published_key, &rkey).await;
    if nothing_to_publish(&map, previous.as_ref()) {
        return Ok(false);
    }

    let fingerprint = pin_channel::fingerprint(&sealing, &substance(&map)?);
    if previous.as_ref().and_then(|p| p.fp.as_deref()) == Some(fingerprint.as_str()) {
        return Ok(false);
    }

    let json = serde_json::to_string(&map).map_err(|e| format!("encode tallies: {e}"))?;
    let published = pin_channel::publish_tallies(
        &ctx.sia,
        &sealing,
        &json,
        head_followers(&settings, channel_id, &map),
    )
    .await?;

    // Record before reclaiming, and keep the generation just superseded alive: a pointer
    // takes seconds to propagate, so a reader can still be resolving the object it
    // replaces. Same keep-2 rule the manifest publish follows — the object reclaimed is
    // the one from two publishes ago, which nothing can still be pointed at.
    crate::write_published(
        &ctx.doc,
        ctx.author_id,
        &published_key,
        &rkey,
        &crate::PublishedState {
            id: published.object_id.clone(),
            url: Some(published.item_url),
            older_id: previous.as_ref().map(|p| p.id.clone()),
            fp: Some(fingerprint),
        },
    )
    .await;

    if let Some(stale) = reclaimable(previous.as_ref(), &published.object_id) {
        crate::reclaim(&ctx.sia, vec![stale], "tallies").await;
    }
    Ok(true)
}

/// The follower count a channel's tallies carry in their head, readable with K alone.
///
/// A private channel's only: its finder may know how many follow it and not who, and the
/// body that says who is under C. A public channel's whole tally opens with K, so its head
/// carries nothing, and a secret channel's finder must learn nothing at all.
fn head_followers(
    settings: &SettingsView,
    channel_id: &str,
    map: &BTreeMap<String, Aggregate>,
) -> Option<u64> {
    let private = settings
        .my_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .is_some_and(|c| c.visibility.as_deref() == Some("private"));
    private.then(|| {
        map.get(channel_id)
            .and_then(|a| a.kinds.get(pin_engagement::KIND_FOLLOW))
            .map_or(0, |t| t.count as u64)
    })
}

/// Whether there is anything worth publishing at all.
///
/// A channel nobody has endorsed folds to an empty map, and publishing that would mint
/// a Sia object — a whole slab — to say "nothing", plus a DHT record pointing at it.
/// That is most channels, most of the time, so it is worth not doing.
///
/// Once something HAS been published the empty map stops being nothing: it means every
/// endorsement was withdrawn, and that has to reach the floor or a reader keeps seeing
/// counts for a set that no longer exists. So the skip is specifically "empty AND never
/// published", not "empty".
fn nothing_to_publish(
    map: &BTreeMap<String, Aggregate>,
    previous: Option<&crate::PublishedState>,
) -> bool {
    map.is_empty() && previous.is_none()
}

/// The object a publish may now reclaim: the one from two generations back.
///
/// Never the generation just superseded — that is the grace copy a reader mid-resolve
/// still needs — and never one that is somehow current again, which a republish of
/// identical bytes would produce.
pub(crate) fn reclaimable(
    previous: Option<&crate::PublishedState>,
    current: &str,
) -> Option<String> {
    let previous = previous?;
    let stale = previous.older_id.as_deref()?;
    if stale.is_empty() || stale == current || stale == previous.id {
        return None;
    }
    Some(stale.to_string())
}

/// Where one subject's published tally lives inside a channel's own doc.
///
/// Shared with the channel-sync loop, which reads the same key out of a replica it holds
/// as a subscriber. Two spellings of it would put an author's counts somewhere their
/// readers never look, and nothing would report an error.
pub(crate) fn tally_key(subject: &str) -> Vec<u8> {
    pin_derive::record_key(pin_derive::ENGAGEMENT_COLLECTION, subject)
}

/// Where one subject's published conversation sits in its channel's doc.
pub(crate) fn conversation_key(subject: &str) -> Vec<u8> {
    pin_derive::record_key(pin_derive::CONVERSATION_COLLECTION, subject)
}

/// Open one of this identity's channel docs. Idempotent, and the same derivation the
/// channel-doc loop uses, so both reach the same replica.
pub(crate) async fn open_channel_doc<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
) -> Result<Doc, String> {
    let seed = pin_derive::channel_doc_seed(&ctx.app_key, channel_id);
    ctx.docs
        .import_namespace(Capability::Write(NamespaceSecret::from_bytes(&seed)))
        .await
        .map_err(|e| format!("channel doc {channel_id}: open: {e}"))
}

/// Pass, wait, repeat — forever. Returned rather than spawned, so the caller decides which
/// executor it belongs on: tokio imposes a `Send` bound a browser can't satisfy, and which
/// executor a task runs on is the one genuinely per-target question here.
/// Whether this pass should read the graph as well as fold.
///
/// Zero and one both mean "every pass", so a caller that doesn't want the split can't
/// accidentally ask for a loop that never crawls — which would leave an identity folding
/// its own records forever and never learning what anyone else did.
fn should_crawl(pass: u32, crawl_every: u32) -> bool {
    crawl_every <= 1 || pass % crawl_every == 0
}

/// Whether this pass should read the graph as well as fold.
///
/// A pass woken OUT OF BAND folds only. The tick it would otherwise advance is what spaces
/// the crawl out, so letting a wake drive it would hand the schedule on which this identity
/// resolves and downloads every directory in its graph to whatever does the waking: twenty
/// likes in a row and a crawl fires. Somebody else's knocks are the sharp version of that,
/// and this identity's own writes are the same shape at a smaller scale. The due crawl
/// isn't lost — the tick hasn't moved, so the next scheduled pass at that tick still takes
/// it.
fn crawl_this_pass(ticks: u32, crawl_every: u32, out_of_band: bool) -> bool {
    !out_of_band && should_crawl(ticks, crawl_every)
}

/// Whether an event says something the FOLD reads has moved.
///
/// An ALLOWLIST, and the same one `identity::directory_moved` is, for the same reason: a
/// collection nobody listed costs one cadence of staleness, where a collection that the
/// pass itself writes on every turn costs a spin. Three collections, all written by
/// somebody other than this loop:
///
/// - `endorse`, `comment` and `settings` are this identity's own acts: a like or a comment
///   of your own moves a count, and a follow is what a pass reads a newly followed person
///   for, whose profile feed is empty on screen until their record is held — see
///   `unread_follows`. Each wakes a pass ONLY as a write from another instance, which may
///   have stopped before anything ran. One made here comes through a command, or through
///   the identity pass's follow reconcile, and those ask for the pass themselves.
/// - `members` is where an invitation or a removal lands. A woken pass publishes the
///   channel's member tree, so a removal locks its member out in seconds rather than at
///   the next cadence. The pass writes only the tree's publish state, which is in
///   `published` and wakes nothing. Only from another instance too: `members::invite` and
///   `members::remove` ask.
///
/// DELIBERATELY ABSENT: `engagement-log`, `crawl`, `tally` and `thread`, which this pass
/// writes as a consequence of running. All four are gated on substance and so would settle
/// rather than spin, but there is nothing to gain: an instance that wrote them already
/// folded, and an instance receiving them by sync receives the folded tally alongside.
///
/// The prefix carries its separator, which matters more here than anywhere else in the
/// tree: `comment/` has SIX siblings it must not match — `comment-object/`, `-seal/`,
/// `-files/`, `-log/`, `-crawl/` and `-deliver/` — and this pass writes three of them.
fn fold_input_moved(event: &LiveEvent) -> bool {
    let (key, remote) = match event {
        LiveEvent::InsertLocal { entry } => (entry.key(), false),
        LiveEvent::InsertRemote { entry, .. } => (entry.key(), true),
        _ => return false,
    };
    let key = String::from_utf8_lossy(key);
    if [
        pin_derive::ENDORSE_COLLECTION,
        pin_derive::COMMENT_COLLECTION,
        crate::SETTINGS_COLLECTION,
        pin_derive::MEMBERS_COLLECTION,
    ]
    .iter()
    .any(|c| key.starts_with(&pin_derive::collection_prefix(c)))
    {
        return remote;
    }
    [
        // A block made or lifted, here or on another instance, moves every count at once.
        pin_derive::BLOCK_COLLECTION,
    ]
    .iter()
    .any(|c| key.starts_with(&pin_derive::collection_prefix(c)))
}

/// What ended a wait.
enum Woke {
    /// The cadence came round.
    Scheduled,
    /// A record the fold reads was written, here or on another instance of this identity.
    Written,
    /// A command asked for a pass: something it reads was just made here.
    Asked,
    /// The doc's stream closed and will not wake us again.
    Ended,
}

/// Pass, wait, repeat — forever.
///
/// Every pass folds; one in `crawl_every` scheduled passes also reads the graph. So a count
/// derived from local records appears at `cadence`, and the expensive half still runs at
/// `cadence * crawl_every`. The first pass crawls, so a fresh start doesn't wait to learn
/// what it missed while it was down.
///
/// KNOCKS RUN BESIDE THE PASSES. `take_knocks` sees each knock through to its subject's
/// tally the moment it lands, and at the start finishes any fold the doc says is owed, while
/// a pass may be minutes into a crawl; the two meet only at the fold, under `fold_lock`.
///
/// AN ASK OR A DOC WRITE WAKES A PASS EARLY: a gesture, a comment or a follow of this
/// identity's own is a command, which asks; one synced in from another instance, an
/// invitation or a block is a write. Without either the cadence exists to poll for them. A
/// woken pass never crawls — see `crawl_this_pass`.
pub async fn run_engagement_loop<N: crate::net::Network>(
    ctx: EngagementContext<N>,
    own_did: String,
    cadence: Duration,
    crawl_every: u32,
    now_iso: impl Fn() -> String,
    on_pass: impl Fn(Result<EngagementOutcome, String>),
) -> ! {
    // Read without pause beside the loop, so the doc never waits on a pass; see `drain`. A
    // doc whose stream is unavailable falls back to the cadence and the inbox, which is
    // slower for a local gesture and never wrong.
    let (drain, pump, events) = crate::drain::drain("curator engagement");
    match ctx.doc.subscribe().await {
        Ok(stream) => drain.add(Box::pin(stream)),
        Err(e) => {
            log::warn!("curator engagement: no doc events ({e}); it wakes on its cadence alone")
        }
    }
    let mut events = Some(Box::pin(events));
    let asked = ctx.asks.engagement_asked();

    // Passes: the cadence, an ask, and a doc write that moved what a fold reads.
    let passes = async {
        let mut ticks: u32 = 0;
        let mut out_of_band = false;
        loop {
            let crawl = crawl_this_pass(ticks, crawl_every, out_of_band);
            let started = n0_future::time::Instant::now();
            on_pass(engagement_once(&ctx, &own_did, now_iso(), crawl, out_of_band).await);
            // A pass that runs long holds back the next one, and an ask waits behind it.
            if started.elapsed() >= FOLD_WAIT_SAID {
                log::warn!(
                    "curator engagement: a {} pass {} took {}s",
                    if crawl { "crawling" } else { "fold-only" },
                    if out_of_band {
                        "out of band"
                    } else {
                        "on the cadence"
                    },
                    started.elapsed().as_secs()
                );
            }

            let scheduled = async {
                let timer = async {
                    n0_future::time::sleep(cadence).await;
                    Woke::Scheduled
                };
                let asked_now = async {
                    asked.wait().await;
                    Woke::Asked
                };
                n0_future::future::race(timer, asked_now).await
            };
            let woke = match events.as_mut() {
                Some(stream) => {
                    let written = async {
                        loop {
                            match stream.next().await {
                                Some(Ok(ev)) if fold_input_moved(&ev) => return Woke::Written,
                                Some(Err(e)) => {
                                    log::warn!(
                                        "curator engagement: a doc event arrived as an error: {e}"
                                    );
                                    continue;
                                }
                                Some(_) => continue,
                                None => return Woke::Ended,
                            }
                        }
                    };
                    n0_future::future::race(scheduled, written).await
                }
                None => scheduled.await,
            };
            out_of_band = match woke {
                Woke::Scheduled => {
                    ticks = ticks.wrapping_add(1);
                    false
                }
                Woke::Written | Woke::Asked => true,
                // Dropped rather than re-polled: a closed stream yields `None` forever, so
                // racing it again would return instantly and turn the cadence into a spin. The
                // pass that follows folds without crawling, which is one redundant fold and
                // then the cadence alone.
                Woke::Ended => {
                    events = None;
                    true
                }
            };
        }
    };

    // Floors a knock's folds moved, waiting for the floor lane. In memory: a restart that
    // drops one leaves it to the crawl, which checks every owned channel's floor.
    let floors_due: std::sync::Mutex<BTreeSet<String>> = Default::default();
    let (floors_asked, floors_wait) = async_channel::bounded::<()>(1);

    // Knocks, beside the passes rather than between them, so a crawl spending minutes on the
    // network never holds a knock back. The two meet only at the fold, which a lock takes in
    // turn. Reported only when there was something to take, so a start with nothing owed says
    // nothing; the cadence brings back a knock a failed call left parked.
    let knocks = async {
        loop {
            if knocked_or_owed(&ctx).await {
                let taken = take_knocks(&ctx, &own_did, now_iso())
                    .await
                    .map_err(|e| format!("taking knocks: {e}"));
                if let Ok(o) = &taken {
                    if !o.floors_due.is_empty() {
                        floors_due
                            .lock()
                            .expect("floors due")
                            .extend(o.floors_due.iter().cloned());
                        let _ = floors_asked.try_send(());
                    }
                }
                on_pass(taken);
            }
            n0_future::future::race(pin_rpc::wait(&ctx.inbox), n0_future::time::sleep(cadence))
                .await;
        }
    };

    // The floor lane: uploads for what the knocks folded, beside them, so a knock is taken
    // while the last one's floor is still uploading. What arrives meanwhile is uploaded on
    // the next turn, together.
    let floors = async {
        loop {
            let _ = floors_wait.recv().await;
            let channels = std::mem::take(&mut *floors_due.lock().expect("floors due"));
            if channels.is_empty() {
                continue;
            }
            on_pass(
                publish_floors(&ctx, &channels)
                    .await
                    .map_err(|e| format!("publishing floors: {e}")),
            );
        }
    };

    n0_future::future::race(
        pump,
        n0_future::future::race(passes, n0_future::future::race(knocks, floors)),
    )
    .await;
    unreachable!("the pump, the passes, the knocks and the floors all run forever")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_moved_knock_queues_only_somebody_followed() {
        let settings: SettingsView =
            serde_json::from_value(serde_json::json!({ "handleFollows": ["did:dht:followed"] }))
                .unwrap();
        let asks = crate::Asks::default();
        let knocks = [
            crate::deliver::moved_knock("did:dht:followed"),
            crate::deliver::moved_knock("did:dht:stranger"),
            crate::deliver::moved_knock("did:dht:me"),
            serde_json::json!({ "moved": 7 }),
        ];
        assert_eq!(take_moved(&settings, "did:dht:me", &knocks, &asks), 1);
        assert_eq!(asks.queue().ready(), ["did:dht:followed"]);
    }

    /// One holder at a time: a second fold waits until the first lets go.
    #[tokio::test]
    async fn the_fold_lock_admits_one_holder_at_a_time() {
        let lock = super::FoldLock::default();
        let first = lock.hold("test").await;
        let second =
            tokio::time::timeout(std::time::Duration::from_millis(100), lock.hold("test")).await;
        assert!(second.is_err(), "a second holder waited");
        drop(first);
        tokio::time::timeout(std::time::Duration::from_millis(100), lock.hold("test"))
            .await
            .expect("and got it once the first let go");
    }

    #[test]
    fn only_a_private_channels_tallies_carry_a_follower_count_in_their_head() {
        let settings = |visibility: &str| -> super::SettingsView {
            serde_json::from_value(serde_json::json!({
                "myChannels": [{ "channelID": "chan", "channelKey": "", "visibility": visibility }],
            }))
            .unwrap()
        };
        let follows = |count: usize| {
            let mut kinds = std::collections::BTreeMap::new();
            kinds.insert(
                pin_engagement::KIND_FOLLOW.to_string(),
                pin_engagement::KindTally {
                    count,
                    ..Default::default()
                },
            );
            let mut map = std::collections::BTreeMap::new();
            map.insert(
                "chan".to_string(),
                super::Aggregate {
                    kinds,
                    updated_at: String::new(),
                },
            );
            map
        };
        assert_eq!(
            super::head_followers(&settings("private"), "chan", &follows(7)),
            Some(7)
        );
        assert_eq!(
            super::head_followers(&settings("private"), "chan", &Default::default()),
            Some(0),
            "followed by nobody is a count too"
        );
        assert_eq!(
            super::head_followers(&settings("public"), "chan", &follows(7)),
            None
        );
        assert_eq!(
            super::head_followers(&settings("secret"), "chan", &follows(7)),
            None
        );
    }

    #[test]
    fn withdrawing_a_follow_of_a_members_only_channel_is_leaving_it() {
        // On Private and Secret alike, following and membership are one, so the follow
        // going is the seat going. On a public channel it is only an unfollow.
        let settings = |visibility: &str| -> SettingsView {
            serde_json::from_value(serde_json::json!({
                "myChannels": [{ "channelID": "chan", "channelKey": "", "visibility": visibility }],
            }))
            .unwrap()
        };
        let unfollow =
            Retraction::sign(&[3u8; 32], pin_engagement::KIND_FOLLOW, "chan", "now").unwrap();
        assert!(super::leaves_members_channel(
            &unfollow,
            &settings("private")
        ));
        assert!(super::leaves_members_channel(
            &unfollow,
            &settings("secret")
        ));
        assert!(!super::leaves_members_channel(
            &unfollow,
            &settings("public")
        ));
    }

    use super::*;
    use crate::testnet::{synced, wrote};

    const SUBJECT: &str = "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a";
    const ALICE: &str = "did:dht:alice";
    const BOB: &str = "did:dht:bob";
    const LIKE: &str = pin_engagement::KIND_LIKE;
    const PIN: &str = pin_engagement::KIND_PIN;

    /// The log keys a pass found, built the way the pass builds them.
    fn keys(triples: &[(&str, &str, &str)]) -> BTreeSet<String> {
        triples
            .iter()
            .map(|(s, k, a)| pin_derive::engagement_log_rkey(s, k, a))
            .collect()
    }

    fn dids(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|d| d.to_string()).collect()
    }

    #[test]
    fn a_fresh_start_crawls_before_it_settles_into_folding() {
        // The first pass reads the graph, so a restart doesn't wait out the slow cadence
        // to learn what happened while it was down.
        assert!(should_crawl(0, 20));
        for pass in 1..20 {
            assert!(!should_crawl(pass, 20), "pass {pass} should only fold");
        }
        assert!(should_crawl(20, 20));
    }

    #[test]
    fn a_loop_asked_not_to_split_still_crawls_every_pass() {
        // Zero would otherwise be a division by zero, and one has to mean "every pass" —
        // either read as "never crawl" would leave an identity folding its own records
        // forever and never learning what anyone else did.
        for pass in 0..5 {
            assert!(should_crawl(pass, 0));
            assert!(should_crawl(pass, 1));
        }
    }

    #[test]
    fn a_knock_folds_but_never_crawls() {
        // Otherwise a stranger sets the schedule on which this identity resolves and
        // downloads every directory in its graph: knocks advance the tick, twenty likes
        // land, and a crawl fires because somebody else decided it should.
        assert!(!crawl_this_pass(0, 20, true));
        assert!(!crawl_this_pass(20, 20, true));
        // Including the case a knock can't opt out of — every pass crawls here, and a
        // knock still must not be what triggers one.
        assert!(!crawl_this_pass(3, 1, true));

        // And the crawl a knock stepped in front of isn't lost: the tick didn't move, so
        // the next scheduled pass at that same tick still takes it.
        assert!(crawl_this_pass(0, 20, false));
        assert!(crawl_this_pass(20, 20, false));
        assert!(!crawl_this_pass(7, 20, false));
    }

    // --- what a knock is worth ---------------------------------------------------

    const SEED: [u8; 32] = [3u8; 32];
    const WHEN: &str = "2026-08-16T12:00:00.000Z";

    fn knocked(subject: &str, when: &str) -> Endorsement {
        Endorsement::sign(
            &SEED,
            pin_engagement::KIND_LIKE,
            subject,
            "bafkreisomething",
            when,
            None,
        )
        .unwrap()
    }

    fn ours(subject: &str) -> SubjectTable {
        SubjectTable::from([(subject.to_string(), "chan".to_string())])
    }

    #[test]
    fn a_signed_knock_about_something_we_publish_is_taken() {
        // The whole point of the knock: an endorsement from someone whose directory this
        // identity has no reason to read, and would therefore never find.
        assert_eq!(
            knock_verdict(&knocked(SUBJECT, WHEN), &ours(SUBJECT), false, None),
            KnockVerdict::Accept
        );
    }

    #[test]
    fn a_knock_that_does_not_verify_is_rejected() {
        // Anyone can dial and send bytes, so the signature is the only thing standing
        // between a count and whatever a stranger felt like asserting.
        let mut forged = knocked(SUBJECT, WHEN);
        forged.subject = SUBJECT.into();
        forged.sig = pin_crypto::b64_encode(&[0u8; 64]);
        assert_eq!(
            knock_verdict(&forged, &ours(SUBJECT), false, None),
            KnockVerdict::Rejected
        );
    }

    #[test]
    fn a_knock_about_somebody_elses_item_is_not_ours_to_count() {
        // A subject is a hash, so one we can't compute over our own items belongs to
        // someone else — and counting it would let anyone inflate any number by
        // knocking us about it.
        assert_eq!(
            knock_verdict(&knocked("other", WHEN), &ours(SUBJECT), false, None),
            KnockVerdict::NotOurs
        );
    }

    #[test]
    fn a_replayed_knock_cannot_displace_something_newer() {
        // THE check a crawled record doesn't need. A directory read is current state at
        // the source; a knock is an assertion pushed at us, so an old one re-sent could
        // otherwise undo a withdrawal or restore a superseded version.
        let old = knocked(SUBJECT, "2026-08-16T11:00:00.000Z");
        assert_eq!(
            knock_verdict(&old, &ours(SUBJECT), false, Some(WHEN)),
            KnockVerdict::Stale
        );
        // Re-sending the identical record is not an update either.
        assert_eq!(
            knock_verdict(&knocked(SUBJECT, WHEN), &ours(SUBJECT), false, Some(WHEN)),
            KnockVerdict::Stale
        );
    }

    // --- what a withdrawal is worth ----------------------------------------------

    fn withdrawn_of(subject: &str, when: &str) -> Retraction {
        Retraction::sign(&SEED, pin_engagement::KIND_LIKE, subject, when).unwrap()
    }

    fn withdrawn(when: &str) -> Retraction {
        withdrawn_of(SUBJECT, when)
    }

    /// A PLACEHOLDER IS SUBSTANCE: a conversation that gains or loses one has moved, for the
    /// copy in the channel doc and for the floor alike.
    #[test]
    fn a_placeholder_moves_a_conversation() {
        let one = Endorsement::sign_comment(
            &[4u8; 32],
            "s",
            "v",
            "t",
            None,
            "said",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let plain = pin_engagement::Conversation {
            comments: vec![one.clone()],
            updated_at: "2026-08-22T12:00:00.000Z".into(),
            withheld: Vec::new(),
        };
        let placed = pin_engagement::Conversation {
            withheld: vec![pin_engagement::WithheldComment {
                id: "comment-id".into(),
                created_at: "2026-08-22T11:00:00.000Z".into(),
            }],
            ..plain.clone()
        };
        assert!(!crate::thread_is_current(Some(&plain), &placed));
        assert!(crate::thread_is_current(Some(&placed), &placed));
        let fingerprint = |c: &pin_engagement::Conversation| {
            conversation_substance(&BTreeMap::from([("s".to_string(), c.clone())])).unwrap()
        };
        assert_ne!(fingerprint(&plain), fingerprint(&placed));
    }

    #[test]
    fn a_conversation_fingerprint_ignores_when_it_was_folded() {
        // Otherwise every cadence mints a fresh Sia object for every channel anyone has ever
        // commented on. The signature covers the body, so it identifies content exactly.
        let one = Endorsement::sign_comment(
            &[4u8; 32],
            "s",
            "v",
            "t",
            None,
            "said",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let mut map = BTreeMap::new();
        map.insert(
            "s".to_string(),
            pin_engagement::Conversation {
                comments: vec![one.clone()],
                updated_at: "2026-08-22T12:00:00.000Z".into(),
                withheld: Vec::new(),
            },
        );
        let first = conversation_substance(&map).unwrap();

        map.get_mut("s").unwrap().updated_at = "2026-08-22T13:00:00.000Z".into();
        assert_eq!(conversation_substance(&map).unwrap(), first);

        // And it does move when what was said moves.
        let two = Endorsement::sign_comment(
            &[5u8; 32],
            "s",
            "v",
            "t",
            None,
            "and this",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        map.get_mut("s").unwrap().comments.push(two);
        assert_ne!(conversation_substance(&map).unwrap(), first);
    }

    #[test]
    fn the_two_floors_publish_under_their_own_state() {
        // One rkey for both would make each publish reclaim the other's object.
        assert_ne!(
            pin_derive::published_engagement_rkey("chan"),
            pin_derive::published_conversation_rkey("chan")
        );
    }

    #[test]
    fn a_retention_stamp_needs_both_lanes_confirmed() {
        let liked =
            Endorsement::sign(&[1u8; 32], pin_engagement::KIND_LIKE, "s", "v", "t", None).unwrap();
        let said = Endorsement::sign_comment(
            &[2u8; 32],
            "s",
            "v",
            "t",
            None,
            "words",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let both: BTreeSet<String> = [liked.actor.clone(), said.actor.clone()]
            .into_iter()
            .collect();
        let only_liker: BTreeSet<String> = [liked.actor.clone()].into_iter().collect();
        let only_commenter: BTreeSet<String> = [said.actor.clone()].into_iter().collect();

        assert!(all_confirmed(
            &[liked.clone()],
            &both,
            &[said.clone()],
            &both
        ));

        // A commenter whose blob failed while their directory read fine. Stamping this as
        // checked would publish a claim about a read that never happened.
        assert!(!all_confirmed(
            &[liked.clone()],
            &both,
            &[said.clone()],
            &only_liker
        ));
        // And the reverse: the comment lane reached them, the gesture lane did not.
        assert!(!all_confirmed(
            &[liked.clone()],
            &only_commenter,
            &[said.clone()],
            &both
        ));

        // Nothing to confirm is confirmed.
        assert!(all_confirmed(&[], &BTreeSet::new(), &[], &BTreeSet::new()));
    }

    #[test]
    fn a_signed_withdrawal_of_something_we_hold_is_applied() {
        // The gap this closes: out of graph, delivery is the only thing that ever ADDED
        // the count, so without this nothing can ever take it away and an unlike is
        // invisible to that author permanently.
        assert_eq!(
            retraction_verdict(
                &withdrawn("2026-08-16T13:00:00.000Z"),
                &ours(SUBJECT),
                false,
                Some(WHEN)
            ),
            RetractionVerdict::Accept
        );
    }

    #[test]
    fn a_forged_withdrawal_is_rejected() {
        // Worth more to an attacker than a forged endorsement: this one takes somebody
        // else's count down.
        let mut forged = withdrawn("2026-08-16T13:00:00.000Z");
        forged.sig = pin_crypto::b64_encode(&[0u8; 64]);
        assert_eq!(
            retraction_verdict(&forged, &ours(SUBJECT), false, Some(WHEN)),
            RetractionVerdict::Rejected
        );
    }

    #[test]
    fn a_withdrawal_that_does_not_say_it_is_one_is_rejected() {
        // `op` is outside the signed bytes, so the signature still holds here and only the
        // check inside `verify` stands between us and acting on a record whose author and
        // reader disagree about what it was.
        let mut mislabelled = withdrawn("2026-08-16T13:00:00.000Z");
        mislabelled.op = "endorse".into();
        assert_eq!(
            retraction_verdict(&mislabelled, &ours(SUBJECT), false, Some(WHEN)),
            RetractionVerdict::Rejected
        );
    }

    #[test]
    fn a_withdrawal_about_somebody_elses_item_is_not_ours() {
        // Signed over the other subject, not swapped afterwards: `subject` is inside the
        // signed bytes, so mutating it makes this a forgery and verification — which comes
        // first, deliberately — answers before ownership is ever considered.
        assert_eq!(
            retraction_verdict(
                &withdrawn_of("other", "2026-08-16T13:00:00.000Z"),
                &ours(SUBJECT),
                false,
                Some(WHEN)
            ),
            RetractionVerdict::NotOurs
        );
    }

    #[test]
    fn a_withdrawal_with_nothing_held_removes_nothing() {
        // The ordinary duplicate: the sender retries until the knock lands, and the second
        // one arrives after the first already took the record out.
        assert_eq!(
            retraction_verdict(
                &withdrawn("2026-08-16T13:00:00.000Z"),
                &ours(SUBJECT),
                false,
                None
            ),
            RetractionVerdict::Nothing
        );
    }

    #[test]
    fn a_withdrawal_older_than_the_gesture_it_names_is_ignored() {
        // They took it back and then did it again. Honouring the older message would undo
        // a gesture that currently stands.
        assert_eq!(
            retraction_verdict(
                &withdrawn("2026-08-16T11:00:00.000Z"),
                &ours(SUBJECT),
                false,
                Some(WHEN)
            ),
            RetractionVerdict::Stale
        );
        // Equal is not newer, for the same reason.
        assert_eq!(
            retraction_verdict(&withdrawn(WHEN), &ours(SUBJECT), false, Some(WHEN)),
            RetractionVerdict::Stale
        );
    }

    #[test]
    fn a_withdrawal_the_directory_still_contradicts_is_ignored() {
        // Not a judgement about which is more truthful: `found` is written back at the end
        // of this pass, so acting on the push would delete a record this same pass restores.
        assert_eq!(
            retraction_verdict(
                &withdrawn("2026-08-16T13:00:00.000Z"),
                &ours(SUBJECT),
                true,
                Some(WHEN)
            ),
            RetractionVerdict::Stale
        );
    }

    #[test]
    fn the_two_kinds_of_knock_are_told_apart_by_what_they_say_they_are() {
        let endorse = serde_json::to_value(knocked(SUBJECT, WHEN)).unwrap();
        let retract = serde_json::to_value(withdrawn(WHEN)).unwrap();
        assert!(matches!(classify_knock(endorse), Some(Knocked::Endorse(_))));
        assert!(matches!(classify_knock(retract), Some(Knocked::Retract(_))));
        // And a withdrawal is never read as the thing it withdraws, which is what an
        // endorsement-first parse with a fallback would eventually get wrong.
        let mut lying = withdrawn(WHEN);
        lying.op = "endorse".into();
        assert!(classify_knock(serde_json::to_value(lying).unwrap()).is_none());
    }

    #[test]
    fn a_withdrawal_and_the_gesture_it_withdraws_agree_on_one_log_key() {
        // If these ever disagreed a withdrawal would verify, be accepted, and remove
        // nothing — the count would stay up with no failure anywhere to say why.
        assert_eq!(
            retraction_log_key(&withdrawn(WHEN)),
            log_key(&knocked(SUBJECT, WHEN))
        );
    }

    #[test]
    fn a_knock_newer_than_what_is_held_is_taken() {
        let fresh = knocked(SUBJECT, "2026-08-16T13:00:00.000Z");
        assert_eq!(
            knock_verdict(&fresh, &ours(SUBJECT), false, Some(WHEN)),
            KnockVerdict::Accept
        );
    }

    #[test]
    fn a_record_this_pass_read_at_its_source_beats_the_knock_of_it() {
        // The actor's own directory is where their current state lives, so a reading of
        // it this pass cannot be improved on by a copy somebody pushed — whatever the
        // timestamps say. A knock arriving alongside is a duplicate, not an update.
        let fresh = knocked(SUBJECT, "2099-01-01T00:00:00.000Z");
        assert_eq!(
            knock_verdict(&fresh, &ours(SUBJECT), true, None),
            KnockVerdict::Stale
        );
    }

    #[test]
    fn verification_is_checked_before_anything_else() {
        // Order matters for what gets reported: an unverifiable record about somebody
        // else's item is a forgery first. Reading it as merely not-ours would hide the
        // one number worth watching climb.
        let mut forged = knocked("other", WHEN);
        forged.sig = pin_crypto::b64_encode(&[0u8; 64]);
        assert_eq!(
            knock_verdict(&forged, &ours(SUBJECT), false, None),
            KnockVerdict::Rejected
        );
    }

    #[test]
    fn a_record_its_actor_still_publishes_is_kept() {
        let rkey = pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE);
        assert_eq!(
            withdrawal(&rkey, &keys(&[(SUBJECT, LIKE, ALICE)]), &dids(&[ALICE])),
            None
        );
    }

    #[test]
    fn a_record_its_actor_no_longer_publishes_is_withdrawn() {
        // Read their directory, the endorsement is gone: that is a withdrawal, and the
        // count has to fall. Without this an unlike would never take effect.
        let rkey = pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE);
        assert_eq!(
            withdrawal(&rkey, &keys(&[]), &dids(&[ALICE])),
            Some(SUBJECT.to_string())
        );
    }

    #[test]
    fn dropping_one_gesture_leaves_the_other_alone() {
        // Alice unliked but still pins. Only the like is withdrawn — before the gesture
        // was in the key these were one record, so one of the two counts was always
        // wrong: either the pin vanished with the like, or the like survived it.
        let like_key = pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE);
        let pin_key = pin_derive::engagement_log_rkey(SUBJECT, PIN, ALICE);
        let found = keys(&[(SUBJECT, PIN, ALICE)]);
        let reached = dids(&[ALICE]);
        assert_eq!(
            withdrawal(&like_key, &found, &reached),
            Some(SUBJECT.to_string())
        );
        assert_eq!(withdrawal(&pin_key, &found, &reached), None);
    }

    #[test]
    fn both_of_an_actors_gestures_fold_into_the_same_subject() {
        // The fold groups by the kind inside each record, so it only reports both counts
        // if both records reach it.
        assert!(folds_into(
            &pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE),
            SUBJECT
        ));
        assert!(folds_into(
            &pin_derive::engagement_log_rkey(SUBJECT, PIN, ALICE),
            SUBJECT
        ));
        // Another item's records are not this item's count.
        let other = "aaxlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a";
        assert!(!folds_into(
            &pin_derive::engagement_log_rkey(other, LIKE, ALICE),
            SUBJECT
        ));
    }

    #[test]
    fn a_record_keyed_before_the_gesture_was_in_it_is_not_folded() {
        // A key this version didn't write is not a record this version can place. Folding
        // by prefix would take one anyway — every key starts with its subject — and count
        // an actor it can neither address nor withdraw.
        let unaddressable = format!("{SUBJECT}:{ALICE}");
        assert!(unaddressable.starts_with(SUBJECT));
        assert!(!folds_into(&unaddressable, SUBJECT));
    }

    #[test]
    fn a_record_belonging_to_an_actor_we_could_not_reach_is_kept() {
        // THE one that matters. An actor we didn't read says nothing about whether they
        // still endorse, so treating their absence as a withdrawal would empty every count
        // they contribute to for as long as their relay, their DHT record, or the network
        // is unhappy.
        let rkey = pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE);
        assert_eq!(withdrawal(&rkey, &keys(&[]), &dids(&[BOB])), None);
        assert_eq!(withdrawal(&rkey, &keys(&[]), &dids(&[])), None);
    }

    #[test]
    fn one_actors_withdrawal_does_not_touch_anothers_record() {
        // Both endorse the same subject; only Bob was read and only Bob stopped. Alice's
        // record is not his to withdraw.
        let alice_key = pin_derive::engagement_log_rkey(SUBJECT, LIKE, ALICE);
        let bob_key = pin_derive::engagement_log_rkey(SUBJECT, LIKE, BOB);
        let found = keys(&[(SUBJECT, LIKE, ALICE)]);
        let reached = dids(&[ALICE, BOB]);
        assert_eq!(withdrawal(&alice_key, &found, &reached), None);
        assert_eq!(
            withdrawal(&bob_key, &found, &reached),
            Some(SUBJECT.to_string())
        );
    }

    #[test]
    fn a_malformed_key_is_left_alone_rather_than_guessed_at() {
        assert_eq!(withdrawal("nocolon", &keys(&[]), &dids(&[ALICE])), None);
    }

    #[test]
    fn the_actor_set_is_every_identity_there_is_a_reason_to_read() {
        // Three sources, because there are three ways to have a reason: a channel you
        // follow, a person you follow wholesale, and an author you subscribe to. Parsed
        // from JSON rather than constructed, so this also pins the settings field names —
        // the class of mistake no compiler on either side can see.
        let settings: SettingsView = serde_json::from_str(
            r#"{
                "follows":[{"didDht":"did:dht:alice","channelID":"c1"}],
                "handleFollows":["did:dht:bob"],
                "subscriptions":[
                  {"channelID":"c2","channelKey":"KK","didDht":"did:dht:carol"},
                  {"channelID":"c3","channelKey":"KK"}
                ]
            }"#,
        )
        .unwrap();

        let actors = graph_actors(&settings);
        assert_eq!(
            actors,
            dids(&["did:dht:alice", "did:dht:bob", "did:dht:carol"])
        );
        // A legacy subscription with no did:dht contributes nobody rather than an empty
        // string, which would be an actor whose directory can never resolve.
        assert!(!actors.contains(""));
    }

    #[test]
    fn an_identity_named_twice_is_read_once() {
        // Following someone's channel AND subscribing to them is ordinary. Their directory
        // is one blob, and fetching it twice per pass would double the crawl's Sia reads.
        let settings: SettingsView = serde_json::from_str(
            r#"{
                "follows":[{"didDht":"did:dht:alice","channelID":"c1"}],
                "handleFollows":["did:dht:alice"],
                "subscriptions":[{"channelID":"c2","channelKey":"KK","didDht":"did:dht:alice"}]
            }"#,
        )
        .unwrap();
        assert_eq!(graph_actors(&settings).len(), 1);
    }

    fn tallies(
        count: usize,
        root: &str,
        updated: &str,
        retention: Option<&str>,
    ) -> BTreeMap<String, Aggregate> {
        let mut kinds = BTreeMap::new();
        kinds.insert(
            pin_engagement::KIND_LIKE.to_string(),
            pin_engagement::KindTally {
                count,
                set_root: root.to_string(),
                sample_actors: vec![ALICE.to_string()],
                retention_checked_at: retention.map(str::to_string),
                records: None,
            },
        );
        let mut map = BTreeMap::new();
        map.insert(
            SUBJECT.to_string(),
            Aggregate {
                kinds,
                updated_at: updated.to_string(),
            },
        );
        map
    }

    #[test]
    fn a_pass_that_only_moved_the_clock_does_not_republish() {
        // THE guard that makes the floor affordable. Every pass restamps `updatedAt`,
        // and every successful retention check restamps `retentionCheckedAt` — so a
        // fingerprint taken over the published map verbatim would mint a fresh Sia
        // object every cadence, for every channel anyone has ever endorsed, forever.
        let before = substance(&tallies(3, "root-a", "2026-08-12T10:00:00.000Z", None)).unwrap();
        let after = substance(&tallies(
            3,
            "root-a",
            "2026-08-12T10:10:00.000Z",
            Some("2026-08-12T10:10:00.000Z"),
        ))
        .unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn a_count_that_moved_republishes() {
        let before = substance(&tallies(3, "root-a", "2026-08-12T10:00:00.000Z", None)).unwrap();
        let after = substance(&tallies(4, "root-b", "2026-08-12T10:00:00.000Z", None)).unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn the_same_count_over_a_different_set_republishes() {
        // One actor withdrawing as another arrives leaves the count identical and the
        // set entirely different. The root is a commitment over the set, which is why
        // it is fingerprinted rather than the number in front of it.
        let before = substance(&tallies(3, "root-a", "2026-08-12T10:00:00.000Z", None)).unwrap();
        let after = substance(&tallies(3, "root-b", "2026-08-12T10:00:00.000Z", None)).unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn a_channels_first_endorsement_republishes() {
        // An empty map has to fingerprint differently from a populated one, or a
        // channel's counts would never reach the floor at all.
        let empty = substance(&BTreeMap::new()).unwrap();
        let one = substance(&tallies(1, "root-a", "2026-08-12T10:00:00.000Z", None)).unwrap();
        assert_ne!(empty, one);
    }

    #[test]
    fn a_channel_nobody_has_endorsed_publishes_nothing() {
        // The common case by a wide margin, and the expensive one to get wrong: an
        // empty map would still mint a Sia object — a whole slab — to say "nothing",
        // and a DHT record pointing at it, on every channel that has never been
        // endorsed.
        assert!(nothing_to_publish(&BTreeMap::new(), None));
    }

    #[test]
    fn a_channel_emptied_of_endorsements_still_publishes_the_emptying() {
        // Once something has been published, empty stops meaning "nothing" and starts
        // meaning "every endorsement was withdrawn" — which has to reach the floor, or
        // a reader keeps seeing counts for a set that no longer exists.
        let previous = state("gen-1", None);
        assert!(!nothing_to_publish(&BTreeMap::new(), Some(&previous)));
    }

    #[test]
    fn a_channel_with_counts_publishes_them() {
        let map = tallies(1, "root-a", "2026-08-12T10:00:00.000Z", None);
        assert!(!nothing_to_publish(&map, None));
    }

    /// One subject's tally, out of the map [`tallies`] builds.
    fn state(id: &str, older: Option<&str>) -> crate::PublishedState {
        crate::PublishedState {
            id: id.to_string(),
            url: None,
            older_id: older.map(str::to_string),
            fp: None,
        }
    }

    #[test]
    fn the_generation_just_superseded_is_left_alive() {
        // The keep-2 rule, and the reason it exists: a pointer takes seconds to
        // propagate, so a reader can still be resolving the object this publish
        // replaces. Reclaiming it turns "slightly stale counts" into "object not
        // found" for everyone mid-read.
        assert_eq!(reclaimable(Some(&state("gen-2", None)), "gen-3"), None);
    }

    #[test]
    fn the_generation_before_that_is_reclaimed() {
        assert_eq!(
            reclaimable(Some(&state("gen-2", Some("gen-1"))), "gen-3"),
            Some("gen-1".to_string())
        );
    }

    #[test]
    fn a_first_publish_reclaims_nothing() {
        assert_eq!(reclaimable(None, "gen-1"), None);
    }

    #[test]
    fn an_object_that_is_current_again_is_never_reclaimed() {
        // Belt and braces against deleting live bytes: neither the object this publish
        // just wrote nor the one it is keeping as grace can be the reclaim target,
        // however the publish state got into that shape.
        assert_eq!(
            reclaimable(Some(&state("gen-1", Some("gen-1"))), "gen-2"),
            None
        );
        assert_eq!(
            reclaimable(Some(&state("gen-2", Some("gen-3"))), "gen-3"),
            None
        );
        // And an empty id names nothing, so it is not a reclaim target either.
        assert_eq!(reclaimable(Some(&state("gen-2", Some(""))), "gen-3"), None);
    }

    fn mark(url: &str, epoch: u32) -> CrawlMark {
        CrawlMark {
            url: url.to_string(),
            epoch,
        }
    }

    #[test]
    fn an_actor_we_have_never_read_is_downloaded() {
        // No mark means nothing in the log to answer from, so there is nothing to skip TO.
        assert!(!may_skip(None, &mark("sia://a", CRAWL_EPOCH)));
    }

    #[test]
    fn an_unchanged_pointer_is_answered_without_a_download() {
        // The whole point: content-addressing makes an identical URL a proof of identical
        // bytes, so last pass's extraction is this pass's answer.
        let held = mark("sia://a", CRAWL_EPOCH);
        assert!(may_skip(Some(&held), &mark("sia://a", CRAWL_EPOCH)));
    }

    #[test]
    fn a_moved_pointer_is_downloaded_again() {
        // A new URL is new bytes — an endorsement added, or withdrawn.
        let held = mark("sia://a", CRAWL_EPOCH);
        assert!(!may_skip(Some(&held), &mark("sia://b", CRAWL_EPOCH)));
    }

    #[test]
    fn a_pointer_read_by_an_older_parse_is_downloaded_again() {
        // The guard that keeps this from being a one-way door. An unchanged pointer proves
        // the BYTES are the same; it says nothing about whether our reading of them is
        // current. Drop the epoch and a new endorsement kind would never reach anyone
        // already crawled — silently, since every pass would report a clean skip.
        let held = mark("sia://a", CRAWL_EPOCH - 1);
        assert!(!may_skip(Some(&held), &mark("sia://a", CRAWL_EPOCH)));
    }

    #[test]
    fn an_own_act_wakes_the_fold_only_from_another_instance() {
        // A gesture, a comment or a follow made here is a command, which asks for the pass.
        // One synced in from another instance of this identity wakes it, since that
        // instance may have stopped before its fold ran.
        for own in ["endorse/like:abc", "comment/abc:def", "settings/self"] {
            assert!(!fold_input_moved(&wrote(own)), "{own} made here");
            assert!(fold_input_moved(&synced(own)), "{own} synced in");
        }
        assert!(!fold_input_moved(&synced("settings-pointer/x")));
        // An invitation or a removal, which republishes the member tree, asks; synced in, it
        // wakes the pass.
        assert!(!fold_input_moved(&wrote("members/chan:abc")));
        assert!(fold_input_moved(&synced("members/chan:abc")));
    }

    #[test]
    fn what_the_pass_itself_writes_does_not_wake_it() {
        // All four are gated on substance and so would settle rather than spin, which is
        // exactly why they need a test: nothing would go wrong loudly. An instance that
        // wrote them has already folded, and one receiving them by sync receives the
        // folded tally alongside.
        assert!(!fold_input_moved(&wrote(
            "engagement-log/like:abc:did:dht:x"
        )));
        assert!(!fold_input_moved(&wrote("crawl/did:dht:x")));
        assert!(!fold_input_moved(&wrote("tally/chan:abc")));
        assert!(!fold_input_moved(&wrote("thread/chan:abc")));
        // The member tree's publish state, written by the pass that published it.
        assert!(!fold_input_moved(&wrote(
            "published/members-band:chan:0:0;"
        )));
        assert!(!fold_input_moved(&wrote("published/members-top:chan")));
        // A receipt is written beside the log record it stamps, and a seen mark whenever
        // somebody opens Activity: neither is anything a fold reads.
        assert!(!fold_input_moved(&wrote(
            "receipt/engagement-log:abc:like:did:dht:x"
        )));
        assert!(!fold_input_moved(&wrote("seen/a1a1")));
        // A block moves every count; the mark recording it is written by the fold itself,
        // and a mute changes nothing anybody else sees.
        assert!(fold_input_moved(&wrote("block/did:dht:x")));
        assert!(!fold_input_moved(&wrote("block-mark/self")));
        assert!(!fold_input_moved(&wrote("mute-person/did:dht:x")));
    }

    #[test]
    fn a_neighbouring_collection_is_not_the_same_collection() {
        // `comment` has SIX siblings and this pass writes three of them, so a prefix match
        // without its separator would wake the loop for its own work on every mint.
        for sibling in [
            "comment-object/abc:def",
            "comment-seal/abc:def",
            "comment-files/abc:def",
            "comment-log/abc:def:did:dht:x",
            "comment-crawl/did:dht:x",
            "comment-deliver/abc:def",
        ] {
            assert!(
                !fold_input_moved(&wrote(sibling)),
                "{sibling} must not read as a comment",
            );
        }
        // And the one that does.
        assert!(fold_input_moved(&synced("comment/abc:def")));
    }
}

#[cfg(test)]
mod own_keys {
    #[test]
    fn a_sealed_comment_on_an_own_channel_opens_under_its_content_key() {
        // Never under K: a comment sealed under K would open for anybody who can find the
        // channel.
        let app_key = [1u8; 32];
        let k = [7u8; 32];
        let settings: crate::SettingsView = serde_json::from_value(serde_json::json!({
            "myChannels": [{
                "channelID": pin_crypto::channel_id(&k),
                "channelKey": pin_crypto::channel_key_to_base64(&k),
            }],
        }))
        .unwrap();
        let keys = super::own_channel_keys(&app_key, &settings, &std::collections::HashMap::new());
        let c = pin_channel::author_sealing(&app_key, &k).content.key;
        assert_eq!(keys, vec![c]);

        // A members-only channel at epoch 2 answers all three, oldest first.
        let id = pin_crypto::channel_id(&k);
        let keys = super::own_channel_keys(
            &app_key,
            &settings,
            &std::collections::HashMap::from([(id.clone(), 2)]),
        );
        let at = |e| pin_derive::channel_content_key(&app_key, &id, e);
        assert_eq!(keys, vec![at(0), at(1), at(2)]);
    }
}
