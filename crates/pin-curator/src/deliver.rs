//! Tell people what this identity endorsed, instead of waiting to be found.
//!
//! Everything else in engagement is pull-shaped: an author's crawl reads the directories
//! of people in their graph and folds what it finds. That works exactly as far as the
//! graph reaches, and no further — an author who has never heard of you does not read your
//! directory, so a like on their post is one they can never count. Delivery is the other
//! half, and it is the ONLY route for engagement from outside the graph.
//!
//! A knock carries the signed record itself, so the receiver verifies it on the spot: a
//! `did:dht` IS its ed25519 public key, so checking costs a parse and no network at all.
//! That is what makes accepting a stranger's knock affordable, and it is why this sends
//! the record rather than a pointer to one — a pointer would make an unauthenticated
//! stranger able to trigger a download.
//!
//! **Who to knock comes from the record where it can.** A public subject carries plaintext
//! coordinates, and the author's did:dht is in them. An unlisted one carries none — that
//! absence IS its tiering — so the target is recovered by recomputing subjects over the
//! subscribed channels this identity holds keys for. Same table either way; only the
//! source differs.
//!
//! **Where to dial comes from the target's own record.** Their published coordinates carry
//! a relay URL per endpoint, so a dial is made from what was resolved rather than by
//! handing a bare node id to iroh's discovery service — see the `instance` module docs for
//! why that distinction is worth the packet space.
//!
//! **Taking one back is pushed too, and has to be.** Withdrawing an endorsement deletes the
//! record where it lived, and an author who found it by crawling our directory sees the
//! absence on their next pass. An author who learned of it by knock has no crawl of us at
//! all — so without a signed withdrawal sent the same way, delivery would only ever ADD to
//! an out-of-graph count and nothing would ever take away.
//!
//! The delivery mark is what makes that possible: it outlives the endorsement, so a mark
//! with nothing behind it IS the withdrawal, and it carries the target because by then the
//! record that named one is gone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use iroh::Endpoint;
use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, engine::LiveEvent, AuthorId};
use n0_future::StreamExt as _;
use pin_engagement::{Endorsement, Retraction};

use crate::instance::dial_addr;
use crate::{read_record, read_settings, InstanceAddr, SettingsView};

/// How long to give one dial before moving to the next endpoint.
///
/// Short on purpose: an identity advertises several endpoints and the first is only the
/// most likely to answer, not the certain one. Waiting out a sleeping desktop would keep
/// us from trying the tab that is actually awake.
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the whole knock gets once a connection is open.
const KNOCK_TIMEOUT: Duration = Duration::from_secs(10);

/// The two kinds of record this loop delivers, and where each keeps its marks.
///
/// Separate keyspaces on both sides. A mark is keyed by the record's own rkey, and the two
/// shapes are `{kind}:{subject}` and `{subject}:{id}` — both a pair around one colon, so a
/// parser told to guess between them would sometimes read a 52-character subject as a kind.
/// What gets built from a misread key here is a SIGNED withdrawal of something else, which
/// is worse than a parse that fails.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Lane {
    /// like, pin, repost — one record per subject per kind.
    Gestures,
    /// Comments, which break that singleton: one actor, several records on one subject.
    Comments,
}

impl Lane {
    const ALL: [Lane; 2] = [Lane::Gestures, Lane::Comments];

    fn records(self) -> &'static str {
        match self {
            Lane::Gestures => pin_derive::ENDORSE_COLLECTION,
            Lane::Comments => pin_derive::COMMENT_COLLECTION,
        }
    }

    fn marks(self) -> &'static str {
        match self {
            Lane::Gestures => pin_derive::DELIVER_COLLECTION,
            Lane::Comments => pin_derive::COMMENT_DELIVER_COLLECTION,
        }
    }

    /// Where the marks for a record about a COMMENT go, knocked to the comment's author.
    fn author_marks(self) -> &'static str {
        match self {
            Lane::Gestures => pin_derive::DELIVER_AUTHOR_COLLECTION,
            Lane::Comments => pin_derive::COMMENT_DELIVER_AUTHOR_COLLECTION,
        }
    }

    /// Where the marks go for the people a record's words mention. Only a comment has words.
    fn mention_marks(self) -> Option<&'static str> {
        match self {
            Lane::Gestures => None,
            Lane::Comments => Some(pin_derive::COMMENT_DELIVER_MENTION_COLLECTION),
        }
    }

    /// The withdrawal a mark left without its record calls for, built from the key alone —
    /// by now the key is the only surviving description of what went.
    ///
    /// `None` for a key this lane cannot read, which is forgotten rather than retried.
    fn withdrawal(self, seed: &[u8], rkey: &str, now_iso: &str) -> Option<Retraction> {
        match self {
            Lane::Gestures => {
                let (kind, subject) = pin_derive::parse_endorse_rkey(rkey)?;
                Retraction::sign(seed, kind, subject, now_iso).ok()
            }
            Lane::Comments => {
                // Named, because a subject alone is ambiguous once one actor can have
                // several comments on it.
                let (subject, id) = pin_derive::parse_comment_rkey(rkey)?;
                Retraction::sign_comment_withdrawal(seed, subject, now_iso, id).ok()
            }
        }
    }
}

/// Everything a delivery pass needs.
pub struct DeliverContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// The endpoint this instance already has. Borrowed rather than bound: a second
    /// endpoint would need its own relay connection, and dialing from the one that is
    /// already up is what a peer sees us as anyway.
    pub endpoint: Endpoint,
    pub app_key: [u8; 32],
    /// For reading a members-only channel's follower list, which is how a member confirms
    /// that somebody a sealed comment mentions may read it. `None` where nothing reads Sia,
    /// which leaves such a mention unconfirmed and tried again.
    pub sia: Option<std::sync::Arc<pin_sia::Session>>,
}

/// What one pass did about ONE endorsement — the decisions it made, in order.
///
/// Kept because the interesting failures here are all silent by nature: a target that
/// can't be worked out, coordinates that name an endpoint without locating it, a dial
/// nobody answers. Each leaves the same trace in the doc as never having tried, which is
/// nothing. A count says a pass delivered nothing; this says why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DeliverStep {
    /// The endorsement, by its own address.
    pub rkey: String,
    /// Who was told, once worked out — the author of the endorsed item, or for a record
    /// about a comment, possibly the comment's author, each with a step of their own.
    pub target: Option<String>,
    /// How many endpoints the target advertises, and how many of those say enough to
    /// dial. `endpoints > 0` with `dialable == 0` is an identity advertised but
    /// unreachable, which is invisible from every other angle.
    pub endpoints: usize,
    pub dialable: usize,
    /// Where those endpoints came from: `held` (the crawl had already read this identity)
    /// or `resolved` (a lookup, because nothing was held or what was held did not answer).
    pub endpoints_from: &'static str,
    /// delivered | already | no target | own | unreachable | withheld | unconfirmed.
    pub result: &'static str,
}

impl DeliverStep {
    /// A step that dialed nobody, or one whose dial is filled in after.
    fn new(rkey: &str, target: Option<String>, result: &'static str) -> Self {
        DeliverStep {
            rkey: rkey.to_string(),
            target,
            endpoints: 0,
            dialable: 0,
            endpoints_from: "none",
            result,
        }
    }
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DeliverOutcome {
    /// Endorsements knocked through to their author this pass.
    pub delivered: usize,
    /// Endorsements already delivered, unchanged since. The steady state.
    pub already: usize,
    /// Endorsements whose author couldn't be reached. Retried next pass — the mark is
    /// only written once a knock lands.
    pub unreachable: usize,
    /// Endorsements with nobody to knock: no reference, and no subscribed channel whose
    /// subjects match. Ordinary for an endorsement made before its channel loaded.
    pub no_target: usize,
    /// Endorsements of this identity's own items. Nothing to deliver — the fold reads
    /// them locally.
    pub own: usize,
    /// Withdrawals knocked through: a gesture taken back, and its author told.
    pub retracted: usize,
    /// Withdrawals whose author couldn't be reached. The mark stays, so the next pass
    /// tries again — an author left counting something withdrawn is the failure this
    /// exists to prevent, and forgetting the mark would make it permanent.
    pub retract_failed: usize,
    /// Delivery marks forgotten without telling anyone: written before marks recorded a
    /// target, so there is nobody to tell.
    pub dropped: usize,
    /// Followers told this identity's directory moved.
    pub moved: usize,
    /// Followers who could not be told. Tried again next pass.
    pub moved_unreachable: usize,
    /// Invitations knocked through to their invitee this pass.
    pub invitations: usize,
    /// Invitations whose invitee could not be reached. Retried next pass; meanwhile the
    /// directory carries the box for an invitee who reads this identity.
    pub invitations_unreachable: usize,
    /// Requests to read a private channel, or withdrawals of one, knocked through to the
    /// channel's author this pass.
    pub requests: usize,
    /// Requests whose author could not be reached. Retried next pass: the mark is written
    /// only once a knock lands, and a request has no other road.
    pub requests_unreachable: usize,
    /// Denials knocked through to their asker this pass.
    pub denials: usize,
    /// Denials whose asker could not be reached. Retried next pass; meanwhile the directory
    /// carries the box.
    pub denials_unreachable: usize,
    /// People a sealed comment mentions who are not in its channel's audience, and so are
    /// not sent it. Marked, so they are not asked about again.
    pub withheld: usize,
    /// People a sealed comment mentions whose place in its audience could not be read this
    /// pass. Not marked, so the next pass asks again.
    pub unconfirmed: usize,
    /// People this identity's posts mention, pointed at the post this pass.
    pub mentions: usize,
    /// People a post mentions who could not be reached. Tried again next pass.
    pub mentions_unreachable: usize,
    /// People told to look again at a post that no longer mentions them.
    pub mentions_recalled: usize,
    /// People to tell that who could not be reached. The mark stays, so it is tried again.
    pub mentions_recall_failed: usize,
    /// One entry per endorsement considered, for when the counts aren't enough to say
    /// what went wrong.
    pub steps: Vec<DeliverStep>,
}

/// What was last delivered for one endorsement, and to whom.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
struct DeliverMark {
    /// The signature of the record that was sent.
    sig: String,
    /// The author it was sent to. `None` on a mention WITHHELD — nobody was told, so a
    /// withdrawal has nobody to reach either.
    ///
    /// Recorded because this mark outlives the endorsement: once the gesture is withdrawn
    /// the record is gone, and with it the reference that named its author and the
    /// subject table entry that could have recovered one. The mark is then the only thing
    /// that still knows who was told, which is exactly who has to hear it was taken back.
    ///
    /// Absent on marks written before retraction existed. Those can only be forgotten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
}

/// Whether an endorsement still needs knocking through.
///
/// Compared by SIGNATURE rather than by presence. An endorsement re-signed against an
/// edited item asserts something new about a different version, and the author has to hear
/// it; a mark that only recorded "delivered" would swallow that silently. The signature is
/// deterministic for given content, so an unchanged record compares equal and a rewritten
/// one does not.
fn needs_delivery(held: Option<&DeliverMark>, sig: &str) -> bool {
    held.map(|m| m.sig.as_str()) != Some(sig)
}

/// Who to knock about one endorsement.
///
/// The record's own coordinates first — a public subject carries the author's did:dht, and
/// it has been checked against the subject hash by then, so it cannot name someone else's
/// channel. Then a person-follow, whose subject is the person. Otherwise the subject is looked up among the channels this identity holds keys
/// for, which is how an unlisted channel's author is found: their record carries no
/// coordinates by design, but we can recompute the subject ourselves. Last, for a comment,
/// the author of the post it names.
fn target_for(record: &Endorsement, subjects: &HashMap<String, String>) -> Option<String> {
    if let Some(r) = &record.reference {
        return Some(r.did_dht.clone());
    }
    // A person-follow names who it is about by naming them: its subject IS their did, and
    // `verify` refuses a follow with no reference whose subject is not one.
    if record.kind == pin_engagement::KIND_FOLLOW && record.subject.starts_with("did:dht:") {
        return Some(record.subject.clone());
    }
    if let Some(host) = subjects.get(&record.subject) {
        return Some(host.clone());
    }
    // A comment names the post it is under, signed, and that post's author hosts the
    // conversation — which is how a reply on a channel this identity neither reads nor caches
    // reaches the person who publishes it. A reply's `post` is checked against nothing, so a
    // commenter can name somebody else; that only sends their own knock to somebody who
    // refuses it as not theirs.
    record.post.as_ref().map(|p| p.did_dht.clone())
}

/// Every subject belonging to a channel this identity reads, mapped to that channel's
/// author.
///
/// READS, not watches: a channel in front of somebody because they follow its author is
/// never in their watch list, and a table built from watches alone left every like, pin,
/// repost and comment on one with nobody to knock — reaching its host only if the host
/// happened to crawl them. The same set the pull loop and the channel-doc sync use.
///
/// Built only when something actually needs it — it opens each cached manifest, and most
/// passes have nothing undelivered at all. A subscription with no did:dht names nobody to
/// knock, and a channel with no cached manifest has no subjects to compute yet; both are
/// ordinary and contribute nothing.
pub(crate) async fn subscribed_subjects(
    ctx: &DeliverContext,
    settings: &SettingsView,
) -> HashMap<String, String> {
    let mut table = HashMap::new();
    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, settings).await;
    for sub in &reading.channels {
        let Some(did) = sub.did_dht.as_deref() else {
            continue;
        };
        let Some(k) = pin_crypto::channel_key_from_base64(&sub.channel_key) else {
            continue;
        };
        let Ok(Some(sealed)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            crate::SUB_COLLECTION,
            &sub.channel_id,
        )
        .await
        else {
            continue;
        };
        let Ok(blob) = String::from_utf8(sealed) else {
            continue;
        };
        // With whatever this identity holds, not K alone: a members-only channel's head
        // carries no read key, and opening it with K would leave its posts without a target,
        // so a comment on one would never be knocked.
        let holdings = crate::Holdings {
            doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
            app_key: Some(&ctx.app_key),
        };
        let Ok((json, _)) =
            crate::open_channel_object(&holdings, &k, &blob, pin_channel::Kind::Manifest, did)
                .await
        else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<pin_manifest::ChannelManifest>(&json) else {
            continue;
        };

        for item in &manifest.items {
            table.insert(
                pin_crypto::engagement_subject(&sub.channel_id, &item.published_at),
                did.to_string(),
            );
            for att in item.attachments.iter().flatten() {
                if let Some(hash) = &att.content_hash {
                    table.insert(
                        pin_crypto::attachment_subject(&sub.channel_id, &item.published_at, hash),
                        did.to_string(),
                    );
                }
            }
        }
    }
    table
}

/// Who to tell about a record, by its subject: the host whose surface it lands on, and —
/// for a comment — the person who wrote it.
pub(crate) struct Targets {
    /// Subject to host: every post and attachment of a channel this identity reads or owns,
    /// and every comment held in a cached conversation of a read or owned channel.
    pub(crate) hosts: HashMap<String, String>,
    /// A comment's subject to whoever wrote it.
    pub(crate) authors: HashMap<String, String>,
    /// By channel, everybody seen commenting in its cached conversations — people a member
    /// can see are in the channel with no read beyond what is held.
    pub(crate) voices: HashMap<String, HashSet<String>>,
}

/// Build the whole table: the read and owned channels' posts, and the comments this
/// identity has seen in the conversations it caches.
async fn targets(ctx: &DeliverContext, settings: &SettingsView, own_did: &str) -> Targets {
    let mut hosts = subscribed_subjects(ctx, settings).await;
    // This identity's own posts. A public one's records carry a reference naming the author,
    // so they never get this far; a members-only one's carry none, and without these a
    // gesture on one — the pin publishing writes for its author — had nobody to go to.
    for (subject, _channel) in crate::own_manifest::owned_post_subjects(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        settings,
    )
    .await
    {
        hosts.insert(subject, own_did.to_string());
    }
    let mut authors = HashMap::new();
    let (comments, voices) = comment_targets(ctx, settings, own_did).await;
    for (subject, (host, author)) in comments {
        hosts.insert(subject.clone(), host);
        authors.insert(subject, author);
    }
    Targets {
        hosts,
        authors,
        voices,
    }
}

/// Every comment in a cached conversation, by its subject, with the host of the channel it
/// is in and the person who wrote it — and, by channel, everybody who wrote one.
///
/// From the conversations this identity already caches — a subscribed channel's arrive by
/// sync, and an owned channel's are its own — because a comment's subject is derived from
/// who wrote it and when, and nothing else about it can be recomputed. A comment never
/// cached here has no recipients from this side; its host still reads it by crawl.
pub(crate) async fn comment_targets(
    ctx: &DeliverContext,
    settings: &SettingsView,
    own_did: &str,
) -> (
    HashMap<String, (String, String)>,
    HashMap<String, HashSet<String>>,
) {
    // The channels this identity reads, as the table of posts does — see
    // `subscribed_subjects` — so a reply in one read by following its author has a host.
    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, settings).await;
    let mut host_of: HashMap<&str, &str> = HashMap::new();
    for sub in &reading.channels {
        if let Some(did) = sub.did_dht.as_deref() {
            host_of.insert(&sub.channel_id, did);
        }
    }
    for owned in &settings.my_channels {
        host_of.insert(&owned.channel_id, own_did);
    }

    let mut out = HashMap::new();
    let mut voices: HashMap<String, HashSet<String>> = HashMap::new();
    let rkeys = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::THREAD_COLLECTION)
        .await
        .unwrap_or_default();
    for rkey in rkeys {
        let Some((channel, host)) = rkey
            .split_once(':')
            .and_then(|(channel, _)| Some((channel, host_of.get(channel)?)))
        else {
            continue;
        };
        let Ok(Some(bytes)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::THREAD_COLLECTION,
            &rkey,
        )
        .await
        else {
            continue;
        };
        let Ok(conversation) = serde_json::from_slice::<pin_engagement::Conversation>(&bytes)
        else {
            continue;
        };
        for comment in conversation.comments {
            voices
                .entry(channel.to_string())
                .or_default()
                .insert(comment.actor.clone());
            out.insert(comment.comment_id(), (host.to_string(), comment.actor));
        }
    }
    (out, voices)
}

/// What to do about one person a SEALED comment mentions.
///
/// A sealed comment is on a post only its channel's members may read, and a knock carries
/// the words in the clear — so somebody outside the channel is never sent it, whatever the
/// composer offered. The picker keeps an honest client from naming them; this keeps a
/// mention typed some other way from leaking.
#[derive(Debug, PartialEq, Eq)]
enum Audience {
    Tell,
    Withhold,
    /// Not known this pass: tried again on the next.
    Later,
}

/// The verdict on somebody not already seen in the channel, from its member list: `Ok(Some)`
/// a list that was read, `Ok(None)` none this identity can read (a Secret channel's members
/// cannot see each other), `Err` a list that would not read.
fn by_members(did: &str, members: &Result<Option<HashSet<String>>, String>) -> Audience {
    match members {
        Ok(Some(members)) if members.contains(did) => Audience::Tell,
        Ok(_) => Audience::Withhold,
        Err(_) => Audience::Later,
    }
}

/// The channel a comment is sealed under, from its mark: `None` for a comment in the clear,
/// `Some(None)` for a mark naming nothing readable — still sealed, since an unreadable
/// instruction is not an absent one.
async fn sealed_under(ctx: &DeliverContext, rkey: &str) -> Option<Option<String>> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::COMMENT_SEAL_COLLECTION,
        rkey,
    )
    .await
    .ok()??;
    Some(
        serde_json::from_slice::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.get("channelID")?.as_str().map(str::to_string)),
    )
}

/// Who a members-only channel's members are, as far as this identity can read them: the
/// roster for its own channel, the follower list its author publishes for one it belongs to.
async fn members_of(
    ctx: &DeliverContext,
    settings: &SettingsView,
    channel_id: &str,
) -> Result<Option<HashSet<String>>, String> {
    if settings
        .my_channels
        .iter()
        .any(|c| c.channel_id == channel_id)
    {
        let seats = crate::members::roster(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id).await?;
        return Ok(Some(
            seats
                .into_iter()
                .filter(|s| s.removed_at.is_none())
                .map(|s| s.did)
                .collect(),
        ));
    }
    let Some((key, author)) = settings
        .subscriptions
        .iter()
        .find(|s| s.channel_id == channel_id)
        .and_then(|s| {
            Some((
                pin_crypto::channel_key_from_base64(&s.channel_key)?,
                s.did_dht.clone()?,
            ))
        })
    else {
        return Ok(None);
    };
    let sia = ctx
        .sia
        .as_ref()
        .ok_or("no Sia session to read the follower list")?;
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    let Some(audit) =
        crate::followers::audit_followers(sia, &holdings, None, &key, &author, None).await?
    else {
        return Ok(None);
    };
    // A held list predates whoever followed since, so it cannot say somebody is outside the
    // audience: read again later.
    if audit.held {
        return Err("the follower list read is held".into());
    }
    // A list whose records do not verify names people nobody signed for.
    if audit.problems.contains(&"unsigned") {
        return Ok(None);
    }
    Ok(Some(audit.followers.into_iter().collect()))
}

/// This identity's records in one lane, by rkey.
async fn own_records(ctx: &DeliverContext, lane: Lane) -> BTreeMap<String, Endorsement> {
    let rkeys = crate::list_rkeys(&ctx.doc, ctx.author_id, lane.records())
        .await
        .unwrap_or_default();
    let mut out = BTreeMap::new();
    for rkey in rkeys {
        let Ok(Some(raw)) =
            read_record(&ctx.doc, &ctx.blobs, ctx.author_id, lane.records(), &rkey).await
        else {
            continue;
        };
        if let Ok(record) = serde_json::from_slice::<Endorsement>(&raw) {
            out.insert(rkey, record);
        }
    }
    out
}

/// Where a target can currently be dialed, in the order they advertised.
async fn resolve_endpoints(did: &str) -> Vec<InstanceAddr> {
    let Ok(records) = pin_pkarr::resolve(did).await else {
        return Vec::new();
    };
    crate::parse_endpoints(&pin_pkarr::rejoin_txt(
        &records,
        crate::identity::IROH_PREFIX,
    ))
}

/// Where a target was last known to be, from what the crawl already read.
///
/// The crawl resolves a packet to find somebody's directory and keeps `_iroh` out of the
/// same answer, so for anyone it has read this is a lookup already paid for — and this
/// loop was resolving the very same key a second time to ask the very same question.
///
/// Empty for an identity nobody has crawled, which is ordinary: a knock's whole purpose is
/// reaching people outside the graph, and those are exactly the ones no crawl has read.
///
/// Every held record's, however long ago it was read. An address that has rotted costs a
/// dial and then the fallback below, which is why trusting one is safe.
async fn held_endpoints(ctx: &DeliverContext, did: &str) -> Vec<InstanceAddr> {
    crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, did)
        .await
        .map(|record| record.reach)
        .unwrap_or_default()
}

/// What reaching one target took.
struct Reached {
    sent: bool,
    endpoints: usize,
    dialable: usize,
    from: &'static str,
}

/// Hand a record to a target, preferring endpoints the crawl already read.
///
/// Two rungs, ordered by what they cost. The crawl resolves a packet to find somebody's
/// directory and keeps `_iroh` out of the same answer, so for anyone it has read the
/// address is a doc read — this loop used to resolve that identical key a second time to
/// ask the identical question.
///
/// Falls back on FAILURE and not merely on absence, which is the part that makes a cached
/// address safe to trust. Endpoints rot: a relay moves, a device stops. Held coordinates
/// that no longer answer cost one dial attempt and then the lookup that would have
/// happened anyway, where trusting them to the end would quietly stop delivering to
/// anybody whose address had changed since the crawl last read them.
async fn reach_target(ctx: &DeliverContext, did: &str, value: &serde_json::Value) -> Reached {
    let held = held_endpoints(ctx, did).await;
    if !held.is_empty() && knock(ctx, &held, value).await {
        return Reached {
            sent: true,
            endpoints: held.len(),
            dialable: held.iter().filter_map(dial_addr).count(),
            from: "held",
        };
    }
    let live = resolve_endpoints(did).await;
    Reached {
        sent: knock(ctx, &live, value).await,
        endpoints: live.len(),
        dialable: live.iter().filter_map(dial_addr).count(),
        from: "resolved",
    }
}

/// Knock once, at whichever advertised endpoint answers first.
///
/// Returns whether the record was handed over. There is no reply to read — a knock is a
/// unidirectional stream by design — so what this can report is that the stream was
/// written and closed cleanly, which is QUIC confirming the peer received it.
/// Hand one record to a target, trying its endpoints in turn.
///
/// Takes the record already as JSON rather than as an `Endorsement`, because the same
/// dial-and-send serves a withdrawal: `pin-rpc` is a courier that never parses what it
/// carries, so what varies between the two is only what was serialized.
async fn knock(
    ctx: &DeliverContext,
    endpoints: &[InstanceAddr],
    record: &serde_json::Value,
) -> bool {
    let frame = pin_rpc::hey_request(record);

    for addr in endpoints.iter().filter_map(dial_addr) {
        let Ok(Ok(conn)) =
            n0_future::time::timeout(DIAL_TIMEOUT, ctx.endpoint.connect(addr, pin_rpc::ALPN)).await
        else {
            continue;
        };
        let sent = n0_future::time::timeout(KNOCK_TIMEOUT, send_knock(&conn, &frame))
            .await
            .unwrap_or(false);
        conn.close(0u32.into(), b"bye");
        if sent {
            return true;
        }
    }
    false
}

/// Hand one knock over, and wait until the receiver has actually taken it.
///
/// The wait is the point. `finish()` closes our side of the stream and says nothing about
/// the peer having read it, so a sender that finished and closed the connection would tear
/// the stream down underneath the receiver's read — marking knocks delivered that never
/// arrived. The receiver closes its (empty) side once it has parked the frame, and resets
/// the stream when it hasn't, so this read completing is what makes the delivery mark
/// honest: a refusal reads as a failure here, no mark is written, and the next pass tries
/// again — the next endpoint first, since another instance of the same identity may have
/// room where this one had none.
async fn send_knock(conn: &iroh::endpoint::Connection, frame: &[u8]) -> bool {
    let Ok((mut send, mut recv)) = conn.open_bi().await else {
        return false;
    };
    if send.write_all(frame).await.is_err() {
        return false;
    }
    if send.finish().is_err() {
        return false;
    }
    // Empty by protocol; what matters is that it completes rather than what it holds.
    recv.read_to_end(pin_rpc::MAX_FRAME).await.is_ok()
}

/// One pass: knock through every endorsement whose author hasn't heard it yet.
///
/// Never gives up the whole pass for one endorsement. An author who can't be reached is
/// counted and left for the next pass, because their being asleep says nothing about
/// anyone else's reachability.
pub async fn deliver_once(
    ctx: &DeliverContext,
    own_did: &str,
    now_iso: &str,
) -> Result<DeliverOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let mut outcome = DeliverOutcome::default();

    // Built lazily: it opens every cached manifest, and a pass with nothing undelivered —
    // which is most of them — needs no table at all. Shared across the lanes, since a
    // comment and a like on one post resolve to the same author.
    let mut subjects: Option<Targets> = None;

    for lane in Lane::ALL {
        deliver_lane(
            ctx,
            lane,
            own_did,
            now_iso,
            &settings,
            &mut subjects,
            &mut outcome,
        )
        .await;
    }
    deliver_mentions(ctx, own_did, &settings, &mut outcome).await;
    deliver_invitations(ctx, own_did, &mut outcome).await;
    deliver_moves(ctx, own_did, &settings, &mut outcome).await;
    deliver_requests(ctx, &mut outcome).await;
    deliver_denials(ctx, &mut outcome).await;
    Ok(outcome)
}

/// Point everybody this identity's own posts mention at the post, and tell them to look
/// again once a mention is gone.
///
/// A pointer rather than the post: the post is already published, signed under its channel's
/// author, and the person mentioned reads it from there — so nothing here has to be trusted,
/// and the same knock serves for "you were mentioned" and "look again". Who is pointed at a
/// post in a members-only channel is limited to its standing members, or the pointer would
/// tell somebody outside it that the channel exists.
///
/// A recall goes out only on sight of the mention being gone: the channel's manifest read and
/// the mention absent from it, or the channel gone from this identity's own. A manifest that
/// will not open says nothing about what is in it.
async fn deliver_mentions(
    ctx: &DeliverContext,
    own_did: &str,
    settings: &SettingsView,
    outcome: &mut DeliverOutcome,
) {
    let mut wanted: BTreeMap<String, (String, pin_engagement::SubjectRef)> = BTreeMap::new();
    let mut read: HashSet<&str> = HashSet::new();
    for owned in &settings.my_channels {
        let Some(manifest) = own_manifest(ctx, &owned.channel_id, &owned.channel_key).await else {
            continue;
        };
        let members = if crate::members_only(settings, &owned.channel_id) {
            match crate::members::roster(&ctx.doc, &ctx.blobs, ctx.author_id, &owned.channel_id)
                .await
            {
                Ok(seats) => Some(
                    seats
                        .into_iter()
                        .filter(|s| s.removed_at.is_none())
                        .map(|s| s.did)
                        .collect::<HashSet<_>>(),
                ),
                // A roster that will not read decides nobody's place, so this channel is
                // neither pointed at nor recalled this pass.
                Err(_) => continue,
            }
        } else {
            None
        };
        read.insert(owned.channel_id.as_str());
        for item in &manifest.items {
            let subject = pin_crypto::engagement_subject(&owned.channel_id, &item.published_at);
            let named = item
                .facets
                .iter()
                .flatten()
                .flat_map(|f| &f.features)
                .filter(|m| m.type_ == pin_engagement::FEATURE_MENTION)
                .map(|m| m.did.as_str());
            for did in named {
                if did == own_did || members.as_ref().is_some_and(|m| !m.contains(did)) {
                    continue;
                }
                wanted.insert(
                    pin_derive::mention_rkey(&owned.channel_id, &subject, did),
                    (
                        did.to_string(),
                        pin_engagement::SubjectRef {
                            did_dht: own_did.to_string(),
                            channel_id: owned.channel_id.clone(),
                            published_at: Some(item.published_at.clone()),
                            attachment: None,
                        },
                    ),
                );
            }
        }
    }

    for (key, (did, post)) in &wanted {
        let sent = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_DELIVER_COLLECTION,
            key,
        )
        .await
        .ok()
        .flatten()
        .is_some();
        if sent {
            continue;
        }
        let reached = reach_target(ctx, did, &crate::mentions::pointer_knock(post)).await;
        let mut step = DeliverStep::new(
            key,
            Some(did.clone()),
            if reached.sent {
                "delivered"
            } else {
                "unreachable"
            },
        );
        step.endpoints = reached.endpoints;
        step.dialable = reached.dialable;
        step.endpoints_from = reached.from;
        outcome.steps.push(step);
        if !reached.sent {
            outcome.mentions_unreachable += 1;
            continue;
        }
        if let Ok(bytes) = serde_json::to_vec(post) {
            let _ = crate::write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_DELIVER_COLLECTION,
                key,
                bytes,
            )
            .await;
        }
        outcome.mentions += 1;
    }

    let owned: HashSet<&str> = settings
        .my_channels
        .iter()
        .map(|c| c.channel_id.as_str())
        .collect();
    let marks = crate::list_rkeys(
        &ctx.doc,
        ctx.author_id,
        pin_derive::MENTION_DELIVER_COLLECTION,
    )
    .await
    .unwrap_or_default();
    for key in marks {
        if wanted.contains_key(&key) {
            continue;
        }
        let Some((channel, _, did)) = pin_derive::parse_mention_rkey(&key) else {
            let _ = forget_mark(ctx, pin_derive::MENTION_DELIVER_COLLECTION, &key).await;
            continue;
        };
        if owned.contains(channel) && !read.contains(channel) {
            continue;
        }
        let Some(post) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_DELIVER_COLLECTION,
            &key,
        )
        .await
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<pin_engagement::SubjectRef>(&b).ok()) else {
            let _ = forget_mark(ctx, pin_derive::MENTION_DELIVER_COLLECTION, &key).await;
            continue;
        };
        if reach_target(ctx, did, &crate::mentions::pointer_knock(&post))
            .await
            .sent
            && forget_mark(ctx, pin_derive::MENTION_DELIVER_COLLECTION, &key).await
        {
            outcome.mentions_recalled += 1;
        } else {
            outcome.mentions_recall_failed += 1;
        }
    }
}

/// One of this identity's own manifests, opened as its author. `None` for one not yet
/// published or that will not open.
async fn own_manifest(
    ctx: &DeliverContext,
    channel_id: &str,
    channel_key: &str,
) -> Option<pin_manifest::ChannelManifest> {
    let k = pin_crypto::channel_key_from_base64(channel_key)?;
    let sealed = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        crate::own_manifest::OWN_MANIFEST_COLLECTION,
        channel_id,
    )
    .await
    .ok()??;
    let blob = String::from_utf8(sealed).ok()?;
    let (json, _) =
        pin_channel::open_as_author(&ctx.app_key, &k, &blob, pin_channel::Kind::Manifest).ok()?;
    serde_json::from_slice(&json).ok()
}

/// An invitation still to be knocked through: where its mark goes, who it is for, the box.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Undelivered {
    pub rkey: String,
    pub invitee: String,
    pub sealed: String,
}

/// The invitations whose invitee has not yet taken the box as it stands: every standing
/// seating's box, less the ones already knocked through unchanged, and less any to this
/// identity itself.
///
/// A removed seating is not here, and nothing is sent about it: a member learns of a
/// removal by failing to climb, and a box they already hold opens only a tree they can no
/// longer climb.
pub(crate) async fn invitations_to_deliver(
    ctx: &DeliverContext,
    own_did: &str,
) -> Vec<Undelivered> {
    let standing = crate::members::standing_invitations(&ctx.doc, &ctx.blobs, ctx.author_id)
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for invitation in standing {
        if invitation.seat.did == own_did {
            continue;
        }
        let rkey = pin_derive::member_rkey(&invitation.channel_id, &invitation.seat.id);
        let sent = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::INVITE_DELIVER_COLLECTION,
            &rkey,
        )
        .await
        .ok()
        .flatten();
        if sent.as_deref() == Some(box_hash(&invitation.sealed).as_bytes()) {
            continue;
        }
        out.push(Undelivered {
            rkey,
            invitee: invitation.seat.did,
            sealed: invitation.sealed,
        });
    }
    out
}

/// What a delivery mark holds: the box's content hash.
fn box_hash(sealed: &str) -> String {
    pin_crypto::content_hash(sealed.as_bytes())
}

/// Record that a box reached its invitee.
pub(crate) async fn mark_invitation_delivered(ctx: &DeliverContext, invitation: &Undelivered) {
    let _ = crate::write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::INVITE_DELIVER_COLLECTION,
        &invitation.rkey,
        box_hash(&invitation.sealed).into_bytes(),
    )
    .await;
}

/// Knock every undelivered invitation through to its invitee, marking each that lands.
///
/// The knock is the fast road and the directory the floor: an invitee who cannot be reached
/// now still finds the box whenever they read this identity, and this pass tries again.
async fn deliver_invitations(ctx: &DeliverContext, own_did: &str, outcome: &mut DeliverOutcome) {
    for invitation in invitations_to_deliver(ctx, own_did).await {
        let knock = crate::membership::invitation_knock(&invitation.sealed);
        if reach_target(ctx, &invitation.invitee, &knock).await.sent {
            mark_invitation_delivered(ctx, &invitation).await;
            outcome.invitations += 1;
        } else {
            outcome.invitations_unreachable += 1;
        }
    }
}

/// The directory URL last told to each follower, by (this identity, follower). In memory:
/// a moved knock is a hint, and a follower not told reads this identity anyway at their
/// next refresh — so a restart that forgets costs one knock each, and keeping it in the doc
/// would cost a write per follower on every like.
static TOLD: std::sync::Mutex<BTreeMap<(String, String), String>> =
    std::sync::Mutex::new(BTreeMap::new());

/// The knock that tells a follower this identity's directory moved: re-read me.
pub(crate) fn moved_knock(own_did: &str) -> serde_json::Value {
    serde_json::json!({ "moved": own_did })
}

/// Everybody known to follow this identity: the actors of the follow records held about it
/// as a person, or about one of its own channels.
async fn followers(
    ctx: &DeliverContext,
    own_did: &str,
    settings: &SettingsView,
) -> BTreeSet<String> {
    let channels: HashSet<&str> = settings
        .my_channels
        .iter()
        .map(|c| c.channel_id.as_str())
        .collect();
    let mut out = BTreeSet::new();
    let Ok(rkeys) = crate::list_rkeys(
        &ctx.doc,
        ctx.author_id,
        pin_derive::ENGAGEMENT_LOG_COLLECTION,
    )
    .await
    else {
        return out;
    };
    for rkey in &rkeys {
        let Some((subject, kind, actor)) = pin_derive::parse_engagement_log_rkey(rkey) else {
            continue;
        };
        if kind == pin_engagement::KIND_FOLLOW
            && actor != own_did
            && (subject == own_did || channels.contains(subject))
        {
            out.insert(actor.to_string());
        }
    }
    out
}

/// Tell every follower this identity's directory moved, once per move: a knock naming this
/// identity, which a follower answers by reading it now rather than at its next refresh.
async fn deliver_moves(
    ctx: &DeliverContext,
    own_did: &str,
    settings: &SettingsView,
    outcome: &mut DeliverOutcome,
) {
    let published_key = pin_derive::published_key(&ctx.app_key);
    let Some(url) = crate::read_published(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &published_key,
        crate::identity::DIRECTORY_RKEY,
    )
    .await
    .and_then(|state| state.url) else {
        return;
    };
    let knock = moved_knock(own_did);
    for follower in followers(ctx, own_did, settings).await {
        let key = (own_did.to_string(), follower.clone());
        let told = TOLD.lock().ok().and_then(|t| t.get(&key).cloned());
        if told.as_deref() == Some(url.as_str()) {
            continue;
        }
        if reach_target(ctx, &follower, &knock).await.sent {
            if let Ok(mut t) = TOLD.lock() {
                t.insert(key, url.clone());
            }
            outcome.moved += 1;
        } else {
            outcome.moved_unreachable += 1;
        }
    }
}

/// Knock every request this identity has made, or withdrawn, that its author has not had.
///
/// The knock is the only road: nothing about a request is published, so an author who
/// cannot be reached now gets it on a later pass, and a request is never lost for it.
async fn deliver_requests(ctx: &DeliverContext, outcome: &mut DeliverOutcome) {
    for request in crate::access::own_requests(&ctx.doc, &ctx.blobs, ctx.author_id).await {
        let hash = crate::access::request_hash(&request);
        let sent = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::JOIN_DELIVER_COLLECTION,
            &request.channel_id,
        )
        .await
        .ok()
        .flatten();
        if sent.as_deref() == Some(hash.as_bytes()) {
            continue;
        }
        let knock = crate::access::request_knock(&request);
        if reach_target(ctx, &request.author, &knock).await.sent {
            let _ = crate::write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::JOIN_DELIVER_COLLECTION,
                &request.channel_id,
                hash.into_bytes(),
            )
            .await;
            outcome.requests += 1;
        } else {
            outcome.requests_unreachable += 1;
        }
    }
}

/// Knock every standing denial its asker has not had, marking each that lands by its box.
async fn deliver_denials(ctx: &DeliverContext, outcome: &mut DeliverOutcome) {
    for denial in crate::access::standing_denials(&ctx.doc, &ctx.blobs, ctx.author_id).await {
        let hash = box_hash(&denial.sealed);
        let sent = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::JOIN_DENIAL_DELIVER_COLLECTION,
            &denial.rkey,
        )
        .await
        .ok()
        .flatten();
        if sent.as_deref() == Some(hash.as_bytes()) {
            continue;
        }
        let knock = crate::access::denial_knock(&denial.sealed);
        if reach_target(ctx, &denial.requester, &knock).await.sent {
            let _ = crate::write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::JOIN_DENIAL_DELIVER_COLLECTION,
                &denial.rkey,
                hash.into_bytes(),
            )
            .await;
            outcome.denials += 1;
        } else {
            outcome.denials_unreachable += 1;
        }
    }
}

/// One lane's pass: deliver what is undelivered, then tell people about what went.
#[allow(clippy::too_many_arguments)]
async fn deliver_lane(
    ctx: &DeliverContext,
    lane: Lane,
    own_did: &str,
    now_iso: &str,
    settings: &SettingsView,
    subjects: &mut Option<Targets>,
    outcome: &mut DeliverOutcome,
) {
    let records = own_records(ctx, lane).await;
    // Read once per channel per pass, and only for a sealed comment naming somebody not
    // already seen there.
    let mut members: HashMap<String, Result<Option<HashSet<String>>, String>> = HashMap::new();

    for (rkey, record) in &records {
        // A record about a post names its host and nobody else. One about a COMMENT has a
        // second person to tell, the comment's author — and only a record with no
        // coordinates can be about a comment, since a `SubjectRef` describes a post and a
        // follow names a person or a channel.
        let may_have_author =
            record.reference.is_none() && record.kind != pin_engagement::KIND_FOLLOW;
        let host_due = needs_delivery(
            read_mark(ctx, lane.marks(), rkey).await.as_ref(),
            &record.sig,
        );
        let author_due = may_have_author
            && needs_delivery(
                read_mark(ctx, lane.author_marks(), rkey).await.as_ref(),
                &record.sig,
            );
        // Everybody the words name, each with a mark of their own, so one asleep holds
        // nobody else back.
        let mut mentions_due: Vec<(String, String)> = Vec::new();
        if let (Some(marks), Some((subject, id))) =
            (lane.mention_marks(), pin_derive::parse_comment_rkey(rkey))
        {
            for did in record.mentions() {
                if did == own_did {
                    continue;
                }
                let key = pin_derive::comment_log_rkey(subject, id, did);
                if needs_delivery(read_mark(ctx, marks, &key).await.as_ref(), &record.sig) {
                    mentions_due.push((key, did.to_string()));
                }
            }
        }
        if !host_due && !author_due && mentions_due.is_empty() {
            outcome.already += 1;
            outcome.steps.push(DeliverStep::new(rkey, None, "already"));
            continue;
        }

        if subjects.is_none() {
            *subjects = Some(targets(ctx, settings, own_did).await);
        }
        let table = subjects.as_ref().expect("just built");
        let host = target_for(record, &table.hosts);
        let author = table.authors.get(&record.subject).cloned();

        // Where each knock's mark goes, under which key, and who it is for.
        let mut recipients: Vec<(&'static str, String, String)> = Vec::new();
        if host_due {
            match &host {
                None => {
                    outcome.no_target += 1;
                    outcome
                        .steps
                        .push(DeliverStep::new(rkey, None, "no target"));
                }
                Some(target) if target == own_did => {
                    // Our own item. The fold reads these straight out of the doc, so there
                    // is nobody to tell.
                    outcome.own += 1;
                    outcome
                        .steps
                        .push(DeliverStep::new(rkey, Some(target.clone()), "own"));
                }
                Some(target) => recipients.push((lane.marks(), rkey.clone(), target.clone())),
            }
        }
        // Not ourselves, and not the host twice: a comment on somebody's own post has one
        // person to tell, and the host's knock already reaches them.
        let author = author.filter(|a| a != own_did && Some(a) != host.as_ref());
        if author_due {
            if let Some(author) = &author {
                recipients.push((lane.author_marks(), rkey.clone(), author.clone()));
            }
        }
        let sealed = if mentions_due.is_empty() {
            None
        } else {
            sealed_under(ctx, rkey).await
        };
        if let Some(marks) = lane.mention_marks() {
            for (key, did) in mentions_due {
                if Some(&did) == host.as_ref() || Some(&did) == author.as_ref() {
                    // Already told as the host or the author, by a lane that retries on its
                    // own. Marked, or every pass would find this mention due and build the
                    // target table for nothing.
                    write_mark(
                        ctx,
                        marks,
                        &key,
                        &DeliverMark {
                            sig: record.sig.clone(),
                            target: Some(did),
                        },
                    )
                    .await;
                    continue;
                }
                let audience = match &sealed {
                    None => Audience::Tell,
                    Some(None) => Audience::Withhold,
                    Some(Some(channel)) => {
                        if table
                            .voices
                            .get(channel)
                            .is_some_and(|seen| seen.contains(&did))
                        {
                            Audience::Tell
                        } else {
                            if !members.contains_key(channel) {
                                let read = members_of(ctx, settings, channel).await;
                                members.insert(channel.clone(), read);
                            }
                            by_members(&did, &members[channel])
                        }
                    }
                };
                match audience {
                    Audience::Tell => recipients.push((marks, key, did)),
                    Audience::Withhold => {
                        write_mark(
                            ctx,
                            marks,
                            &key,
                            &DeliverMark {
                                sig: record.sig.clone(),
                                target: None,
                            },
                        )
                        .await;
                        outcome.withheld += 1;
                        outcome
                            .steps
                            .push(DeliverStep::new(rkey, Some(did), "withheld"));
                    }
                    Audience::Later => {
                        outcome.unconfirmed += 1;
                        outcome
                            .steps
                            .push(DeliverStep::new(rkey, Some(did), "unconfirmed"));
                    }
                }
            }
        }

        let Ok(value) = serde_json::to_value(record) else {
            outcome.no_target += 1;
            continue;
        };
        for (marks, mark_key, target) in recipients {
            let reached = reach_target(ctx, &target, &value).await;
            let sent = reached.sent;
            let mut step = DeliverStep::new(
                rkey,
                Some(target.clone()),
                if sent { "delivered" } else { "unreachable" },
            );
            step.endpoints = reached.endpoints;
            step.dialable = reached.dialable;
            step.endpoints_from = reached.from;
            outcome.steps.push(step);
            if sent {
                write_mark(
                    ctx,
                    marks,
                    &mark_key,
                    &DeliverMark {
                        sig: record.sig.clone(),
                        target: Some(target),
                    },
                )
                .await;
                outcome.delivered += 1;
            } else {
                // No mark: an undelivered record stays undelivered, and the next pass tries
                // again. Recording a knock that didn't land would lose it for good.
                outcome.unreachable += 1;
            }
        }
    }

    for collection in [
        Some(lane.marks()),
        Some(lane.author_marks()),
        lane.mention_marks(),
    ]
    .into_iter()
    .flatten()
    {
        let orphans = retract_orphans(ctx, lane, collection, &records, now_iso).await;
        outcome.retracted += orphans.retracted;
        outcome.retract_failed += orphans.failed;
        outcome.dropped += orphans.dropped;
    }
}

/// What became of the marks with no endorsement behind them.
#[derive(Default)]
struct Orphans {
    retracted: usize,
    failed: usize,
    dropped: usize,
}

/// Who to tell that a record went, and what to tell them.
///
/// `None` when there is nothing to say or nobody to say it to — a mark written before
/// targets were recorded, or a key this lane cannot read. Those are forgotten, since
/// retrying something that can never be built would keep the mark forever.
fn withdrawal_from<'a>(
    lane: Lane,
    seed: &[u8],
    rkey: &str,
    mark: Option<&'a DeliverMark>,
    now_iso: &str,
) -> Option<(&'a str, Retraction)> {
    let target = mark?.target.as_deref()?;
    Some((target, lane.withdrawal(seed, rkey, now_iso)?))
}

/// Tell the authors of withdrawn endorsements that they were withdrawn.
///
/// A mark with no endorsement behind it means the gesture is gone: the record was deleted
/// where it lived, and this is the receipt of having told somebody about it. An author who
/// found the endorsement by crawling our directory sees the absence on their next pass, but
/// one who learned of it by knock has no crawl of us at all — so without this they count it
/// forever, and the count is wrong in the direction that flatters.
///
/// The mark is deleted only once the withdrawal has landed. An unreachable author leaves it
/// in place to be retried, which is the same rule delivery follows and for the same reason:
/// forgetting a knock that didn't arrive makes the error permanent.
///
/// The subject and kind come from the mark's own key, since by now they exist nowhere else.
async fn retract_orphans(
    ctx: &DeliverContext,
    lane: Lane,
    collection: &str,
    records: &BTreeMap<String, Endorsement>,
    now_iso: &str,
) -> Orphans {
    let marks = crate::list_rkeys(&ctx.doc, ctx.author_id, collection)
        .await
        .unwrap_or_default();
    let seed = pin_derive::did_dht_seed(&ctx.app_key);
    let mut out = Orphans::default();

    for rkey in marks {
        // A mention's mark is keyed by the comment AND the person, and stands only while the
        // comment still names them. Every other mark is keyed by its record alone.
        let (record_key, standing) = if Some(collection) == lane.mention_marks() {
            match pin_derive::parse_comment_log_rkey(&rkey) {
                Some((subject, id, did)) => {
                    let key = pin_derive::comment_rkey(subject, id);
                    let standing = records
                        .get(&key)
                        .is_some_and(|r| r.mentions().contains(did));
                    (key, standing)
                }
                None => (String::new(), false),
            }
        } else {
            (rkey.clone(), records.contains_key(&rkey))
        };
        if standing {
            continue;
        }
        let held = read_mark(ctx, collection, &rkey).await;
        // Stamped now, since when it was withdrawn was never observed. Later is the safe
        // direction: a withdrawal is honoured only if it is newer than the record it
        // names, so noticing late can only make it more clearly newer.
        let Some((target, record)) =
            withdrawal_from(lane, &seed, &record_key, held.as_ref(), now_iso)
        else {
            if forget_mark(ctx, collection, &rkey).await {
                out.dropped += 1;
            }
            continue;
        };
        let Ok(value) = serde_json::to_value(&record) else {
            out.failed += 1;
            continue;
        };

        if reach_target(ctx, target, &value).await.sent && forget_mark(ctx, collection, &rkey).await
        {
            out.retracted += 1;
        } else {
            out.failed += 1;
        }
    }
    out
}

async fn forget_mark(ctx: &DeliverContext, marks: &str, rkey: &str) -> bool {
    crate::delete_record(&ctx.doc, ctx.author_id, marks, rkey)
        .await
        .is_ok()
}

async fn read_mark(ctx: &DeliverContext, marks: &str, rkey: &str) -> Option<DeliverMark> {
    let raw = read_record(&ctx.doc, &ctx.blobs, ctx.author_id, marks, rkey)
        .await
        .ok()??;
    serde_json::from_slice(&raw).ok()
}

async fn write_mark(ctx: &DeliverContext, marks: &str, rkey: &str, mark: &DeliverMark) {
    let Ok(bytes) = serde_json::to_vec(mark) else {
        return;
    };
    let _ = crate::write_record(&ctx.doc, ctx.author_id, marks, rkey, bytes).await;
}

/// Whether an event says this identity endorsed or commented on something.
///
/// Both directions count. A local write is this instance's own click; a remote one is
/// another instance of the same identity syncing in a record it may not have been in a
/// position to deliver itself, and whichever instance is up should carry it.
///
/// Everything else in the doc — tallies, the engagement log, this loop's own delivery
/// marks — is other work, and waking on it would run a pass per doc write. The marks
/// matter most: waking on those is a loop feeding itself.
fn deliverable_written(event: &LiveEvent) -> bool {
    let (key, remote) = match event {
        LiveEvent::InsertLocal { entry } => (entry.key(), false),
        LiveEvent::InsertRemote { entry, .. } => (entry.key(), true),
        _ => return false,
    };
    let key = String::from_utf8_lossy(key);
    // A gesture or a comment made here asks for delivery itself (`gesture`), and so does the
    // identity loop for the follows it signs; so do an invitation (`members`), a request or
    // its withdrawal, and a denial (`access`), and a post published or edited, whose
    // mentions are pointed at it (`own_manifest`). One that syncs in from another instance
    // of this identity is the one that wakes it: that instance may have stopped before it
    // knocked.
    remote
        && Lane::ALL
            .iter()
            .map(|lane| lane.records())
            .chain([
                pin_derive::MEMBERS_COLLECTION,
                pin_derive::JOIN_REQUEST_COLLECTION,
                pin_derive::JOIN_DECISION_COLLECTION,
                crate::own_manifest::OWN_MANIFEST_COLLECTION,
            ])
            .any(|c| key.starts_with(&pin_derive::collection_prefix(c)))
}

/// What ended a wait.
enum Woke {
    /// A record was written, so there is something new to deliver.
    Written,
    /// The cadence came round.
    Timeout,
    /// The doc's stream closed and will not wake us again.
    Ended,
    /// A command asked for delivery: a gesture of this identity's was just made or taken
    /// back.
    Asked,
}

/// Pass, wait, repeat — forever.
///
/// Woken by an endorsement being written, because a cadence alone cannot be short enough:
/// a like is a thing a person just did, and waiting out even a settled cadence to send it
/// is latency the author sees as a count that isn't there yet. The two cadences are the
/// backstop under that — a pass with something outstanding comes round quickly, a settled
/// one waits — so a wake that never arrives costs freshness rather than delivery.
///
/// Held for `settle` after a wake, so a burst costs one pass rather than one each: pinning
/// a channel writes an endorsement per item.
///
/// The clock belongs to the caller for the same reason every other loop's does.
pub async fn run_deliver_loop(
    ctx: DeliverContext,
    asked: crate::Asked,
    own_did: String,
    cadence: Duration,
    retry: Duration,
    settle: Duration,
    now_iso: impl Fn() -> String,
    on_pass: impl Fn(&Result<DeliverOutcome, String>),
) -> ! {
    // A doc whose stream is unavailable falls back to the cadence alone, which is slower
    // but never wrong.
    // Read without pause beside the loop, so the doc never waits on a pass; see `drain`.
    let (drain, pump, events) = crate::drain::drain("curator deliver");
    match ctx.doc.subscribe().await {
        Ok(stream) => drain.add(Box::pin(stream)),
        Err(e) => log::warn!("curator deliver: no doc events ({e}); it wakes on its cadence alone"),
    }
    let mut events = Some(Box::pin(events));
    let run = async {
        loop {
            let outcome = deliver_once(&ctx, &own_did, &now_iso()).await;
            // A FAILED pass counts as outstanding too. Its commonest cause is settings not
            // being written yet, which is where every fresh instance starts — and settling on
            // that would put the first knock a whole cadence away, on the one path engagement
            // from outside the graph has.
            let outstanding = !matches!(&outcome, Ok(o) if o.unreachable == 0 && o.no_target == 0 && o.retract_failed == 0);
            on_pass(&outcome);
            let wait = if outstanding { retry } else { cadence };

            let asked_now = async {
                asked.wait().await;
                Woke::Asked
            };
            let woke = match events.as_mut() {
                Some(stream) => {
                    let woken = async {
                        loop {
                            match stream.next().await {
                                Some(Ok(ev)) if deliverable_written(&ev) => return Woke::Written,
                                Some(Err(e)) => {
                                    log::warn!(
                                        "curator deliver: a doc event arrived as an error: {e}"
                                    );
                                    continue;
                                }
                                Some(_) => continue,
                                None => return Woke::Ended,
                            }
                        }
                    };
                    let timeout = async {
                        n0_future::time::sleep(wait).await;
                        Woke::Timeout
                    };
                    n0_future::future::race(n0_future::future::race(woken, timeout), asked_now)
                        .await
                }
                None => {
                    n0_future::future::race(
                        async {
                            n0_future::time::sleep(wait).await;
                            Woke::Timeout
                        },
                        asked_now,
                    )
                    .await
                }
            };
            match woke {
                Woke::Written => n0_future::time::sleep(settle).await,
                // At once: a knock is idempotent, and the wait is the delay between a like and
                // its author holding it.
                Woke::Timeout | Woke::Asked => {}
                // Dropped rather than re-polled: a closed stream yields `None` forever, so
                // racing it again would return instantly and turn the cadence into a spin.
                Woke::Ended => events = None,
            }
        }
    };
    n0_future::future::race(pump, run).await;
    unreachable!("the pump and the loop both run forever")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBJECT: &str = "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a";

    /// A local write of `key`, as the engine reports one.
    fn wrote(key: &str) -> LiveEvent {
        let id = iroh_docs::sync::RecordIdentifier::new(
            iroh_docs::NamespaceId::from(&[1u8; 32]),
            iroh_docs::AuthorId::from(&[2u8; 32]),
            key,
        );
        // A non-empty length: `Record::new` insists a zero-length record carry the hash of
        // the empty range, and the length is nothing to do with what's under test.
        let record = iroh_docs::sync::Record::new(iroh_blobs::Hash::from([3u8; 32]), 1, 0);
        LiveEvent::InsertLocal {
            entry: iroh_docs::sync::Entry::new(id, record),
        }
    }

    #[tokio::test]
    async fn an_invitation_is_delivered_until_it_lands_and_never_after_a_removal() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let endpoint = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
            .await
            .expect("bind");
        let ctx = DeliverContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            endpoint,
            app_key: me.app_key,
            sia: None,
        };
        let k = me.channel_key();
        let invite = |did: &'static str| {
            let me = &me;
            async move {
                crate::members::invite(
                    &me.doc,
                    &me.blobs,
                    me.author_id,
                    &me.app_key,
                    &k,
                    did,
                    &pin_crypto::enc_public(&[2u8; 32]),
                    "2026-10-01T00:00:00Z",
                    &Default::default(),
                )
                .await
                .unwrap()
            }
        };
        let undelivered = || invitations_to_deliver(&ctx, &me.did);

        let seat = invite("did:dht:bob").await;
        // Seating oneself is nobody to tell.
        crate::members::invite(
            &me.doc,
            &me.blobs,
            me.author_id,
            &me.app_key,
            &k,
            &me.did,
            &pin_crypto::enc_public(&pin_derive::enc_key_seed(&me.app_key)),
            "2026-10-01T00:00:00Z",
            &Default::default(),
        )
        .await
        .unwrap();
        let pending = undelivered().await;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].invitee, "did:dht:bob");
        // Landed: not sent again.
        mark_invitation_delivered(&ctx, &pending[0]).await;
        assert!(undelivered().await.is_empty());

        // A box put back after going missing is a new box, and goes again.
        let channel_id = pin_crypto::channel_id(&k);
        crate::delete_record(
            &me.doc,
            me.author_id,
            pin_derive::INVITE_BOX_COLLECTION,
            &pin_derive::member_rkey(&channel_id, &seat.id),
        )
        .await
        .unwrap();
        invite("did:dht:bob").await;
        assert_eq!(undelivered().await.len(), 1);

        // Removed before it landed: nothing to send.
        crate::members::remove(
            &me.doc,
            &me.blobs,
            me.author_id,
            &channel_id,
            "did:dht:bob",
            "2026-10-02T00:00:00Z",
            &Default::default(),
        )
        .await
        .unwrap();
        assert!(undelivered().await.is_empty());
    }

    #[test]
    fn only_a_deliverable_record_wakes_delivery() {
        // A gesture made here asks for delivery itself; one synced in from another instance
        // of this identity wakes it, since that instance may have stopped before it knocked.
        assert!(!deliverable_written(&wrote("endorse/like:abc")));
        assert!(deliverable_written(&crate::testnet::synced(
            "endorse/like:abc"
        )));
        // Both lanes, or a comment would wait out a whole cadence — and a comment is a
        // thing a person just wrote, sitting on somebody else's post.
        assert!(!deliverable_written(&wrote("comment/abc:def")));
        assert!(deliverable_written(&crate::testnet::synced(
            "comment/abc:def"
        )));
        assert!(!deliverable_written(&wrote("comment-deliver/abc:def")));
        // An invitation lands as a seating, a request and a denial as their own records, all
        // written by Curator code that asks; synced in, they wake it. Their delivery marks
        // must not wake the loop.
        for own in [
            "members/chan:seat",
            "join-request/chan",
            "join-decision/chan:did:dht:x",
        ] {
            assert!(!deliverable_written(&wrote(own)), "{own} made here");
            assert!(
                deliverable_written(&crate::testnet::synced(own)),
                "{own} synced in"
            );
        }
        assert!(!deliverable_written(&wrote("invite-deliver/chan:seat")));
        assert!(!deliverable_written(&wrote("invite-box/chan:seat")));
        // A post published asks: who it names is pointed at it now, not a cadence from now.
        // Synced in, it wakes the loop. Its marks are its own and must not wake the loop that
        // writes them.
        assert!(!deliverable_written(&wrote("channel/chan")));
        assert!(deliverable_written(&crate::testnet::synced("channel/chan")));
        assert!(!deliverable_written(&wrote(
            "mention-deliver/chan:abc:did:dht:x"
        )));

        // The one that would feed the loop itself: a pass writes a mark for everything it
        // delivers, so waking on those means a knock schedules the pass that follows it,
        // forever.
        assert!(!deliverable_written(&wrote("deliver/like:abc")));
        assert!(!deliverable_written(&wrote("deliver-author/like:abc")));
        assert!(!deliverable_written(&wrote(
            "comment-deliver-author/abc:def"
        )));
        assert!(!deliverable_written(&wrote("seen/a1a1")));
        // And the doc carries every other loop's writes. Tallies alone land on a
        // 30-second cadence, so waking on them is a pass per tally for as long as anyone
        // is endorsing anything.
        assert!(!deliverable_written(&wrote("tally/chan:abc")));
        assert!(!deliverable_written(&wrote(
            "engagement-log/abc:like:did:dht:x"
        )));

        // Swarm churn says who we're talking to, not that anything was written.
        let peer = iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap();
        assert!(!deliverable_written(&LiveEvent::NeighborUp(peer)));
    }

    fn record(sig: &str, reference: Option<&str>) -> Endorsement {
        Endorsement {
            kind: pin_engagement::KIND_LIKE.into(),
            actor: "did:dht:me".into(),
            subject: SUBJECT.into(),
            version: "bafkreisomething".into(),
            created_at: "2026-08-16T12:00:00.000Z".into(),
            sig: sig.into(),
            reference: reference.map(|did| pin_engagement::SubjectRef {
                did_dht: did.into(),
                channel_id: "chan".into(),
                published_at: Some("2026-08-16T12:00:00.000Z".into()),
                attachment: None,
            }),
            body: None,
            body_url: None,
            attachments: Vec::new(),
            facets: Vec::new(),
            post: None,
        }
    }

    fn mark(sig: &str) -> DeliverMark {
        DeliverMark {
            sig: sig.into(),
            target: Some("did:dht:author".into()),
        }
    }

    const SEED: [u8; 32] = [3u8; 32];
    const WHEN: &str = "2026-08-22T12:00:00.000Z";
    const SUBJECT_HASH: &str = "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a";

    #[test]
    fn an_orphaned_mark_says_who_to_tell_and_what_about() {
        // The mark outlives the record, so by the time a withdrawal is noticed this key and
        // this target are the only surviving description of what went.
        let rkey = pin_derive::endorse_rkey("like", SUBJECT_HASH);
        let held = mark("sig-a");
        let (target, record) =
            withdrawal_from(Lane::Gestures, &SEED, &rkey, Some(&held), WHEN).unwrap();
        assert_eq!(target, "did:dht:author");
        assert_eq!(record.kind, "like");
        assert_eq!(record.subject, SUBJECT_HASH);
        // A gesture is a singleton at its address, so there is nothing to name.
        assert_eq!(record.target, None);
        assert!(record.verify().is_ok());
    }

    #[test]
    fn an_orphaned_comment_mark_names_the_comment_that_went() {
        // The reason the lanes are separate. One actor can leave several comments on one
        // subject, so a withdrawal naming only the subject would be ambiguous across them —
        // and this key is all that is left to build it from.
        let id = "pcuo7dgvhdlgkmqk6dqxvxqxrvpwbeh7kfxvcmtzegkkxpn2xtxq";
        let rkey = pin_derive::comment_rkey(SUBJECT_HASH, id);
        let held = mark("sig-a");
        let (target, record) =
            withdrawal_from(Lane::Comments, &SEED, &rkey, Some(&held), WHEN).unwrap();
        assert_eq!(target, "did:dht:author");
        assert_eq!(record.kind, pin_engagement::KIND_COMMENT);
        assert_eq!(record.subject, SUBJECT_HASH);
        assert_eq!(record.target.as_deref(), Some(id));
        assert!(record.verify().is_ok());
    }

    #[test]
    fn each_lane_reads_its_own_key_shape() {
        // Both shapes are a pair around one colon, so either parses as the other. A comment
        // key read as a gesture key yields a KIND of 52 base32 characters and a subject of
        // the comment id — a signed withdrawal of something that was never endorsed.
        let id = "pcuo7dgvhdlgkmqk6dqxvxqxrvpwbeh7kfxvcmtzegkkxpn2xtxq";
        let comment_key = pin_derive::comment_rkey(SUBJECT_HASH, id);
        let misread = Lane::Gestures
            .withdrawal(&SEED, &comment_key, WHEN)
            .unwrap();
        assert_eq!(misread.kind, SUBJECT_HASH);
        assert_ne!(misread.subject, SUBJECT_HASH);

        // Which is why they never share a keyspace.
        assert_ne!(Lane::Gestures.marks(), Lane::Comments.marks());
        assert_ne!(Lane::Gestures.records(), Lane::Comments.records());
    }

    #[test]
    fn a_mark_with_nobody_to_tell_is_forgotten_rather_than_retried() {
        // Written before marks recorded a target. Nothing can be built from it, so
        // retrying would keep it forever and tell no one.
        let rkey = pin_derive::endorse_rkey("like", "subject");
        let legacy = DeliverMark {
            sig: "sig-a".into(),
            target: None,
        };
        assert!(withdrawal_from(Lane::Gestures, &SEED, &rkey, Some(&legacy), WHEN).is_none());
        assert!(withdrawal_from(Lane::Gestures, &SEED, &rkey, None, WHEN).is_none());

        // And a key neither lane can read: signing a withdrawal from a half-read key would
        // assert something about a subject that doesn't exist.
        for lane in Lane::ALL {
            assert!(withdrawal_from(lane, &SEED, "nocolon", Some(&mark("sig-a")), WHEN).is_none());
        }
    }

    #[test]
    fn an_endorsement_nobody_has_been_told_about_is_delivered() {
        assert!(needs_delivery(None, "sig-a"));
    }

    #[test]
    fn one_already_delivered_is_not_sent_again() {
        // The steady state. Without this every pass would re-knock every endorsement
        // this identity has ever made, at every author it has ever engaged with.
        assert!(!needs_delivery(Some(&mark("sig-a")), "sig-a"));
    }

    #[test]
    fn a_re_signed_endorsement_is_delivered_again() {
        // An endorsement rewritten against an edited item asserts something new about a
        // different version, and the author has to hear it. A mark that only recorded
        // "delivered" rather than what was delivered could not tell the two apart.
        assert!(needs_delivery(Some(&mark("sig-a")), "sig-b"));
    }

    #[test]
    fn a_public_records_own_coordinates_name_its_target() {
        // Already checked against the subject hash by the time it is held, so it cannot
        // name someone else's channel.
        let table = HashMap::new();
        assert_eq!(
            target_for(&record("s", Some("did:dht:author")), &table),
            Some("did:dht:author".to_string())
        );
    }

    #[test]
    fn an_unlisted_records_target_is_recovered_from_the_channels_we_hold() {
        // The record carries no coordinates — that absence IS the tiering — so the author
        // is found by recomputing the subject over a channel we hold the key for.
        let table = HashMap::from([(SUBJECT.to_string(), "did:dht:author".to_string())]);
        assert_eq!(
            target_for(&record("s", None), &table),
            Some("did:dht:author".to_string())
        );
    }

    #[test]
    fn a_person_follow_names_the_person_as_its_target() {
        let follow =
            Endorsement::sign_person_follow(&[7u8; 32], "did:dht:them", "2026-09-28").unwrap();
        assert_eq!(
            target_for(&follow, &HashMap::new()),
            Some("did:dht:them".to_string())
        );

        // Only a follow: a like with no reference whose subject happens to look like a did
        // is not a message to that did.
        let mut like = record("s", None);
        like.subject = "did:dht:them".into();
        assert_eq!(target_for(&like, &HashMap::new()), None);
    }

    #[test]
    fn an_endorsement_with_nobody_to_tell_is_left_alone() {
        // No coordinates and no matching channel: an endorsement made before its channel
        // loaded, or of one no longer subscribed. Not an error, and nothing to knock.
        assert_eq!(target_for(&record("s", None), &HashMap::new()), None);
    }

    /// A node id in the form an endpoint publishes it.
    ///
    /// HEX, because that is what `EndpointId`'s `Display` emits and the instance registry
    /// registers `endpoint.id().to_string()`. `FromStr` also accepts z-base32, so a
    /// hand-written literal in the other encoding parses happily and then fails to compare
    /// — which is why this is derived from a parse rather than written out twice.
    fn node_id() -> String {
        "1238ae212c14022ec58c4d4f3a8d97c88308caa7bee544a930bd9902c7d40ee1"
            .parse::<iroh::EndpointId>()
            .expect("a valid key")
            .to_string()
    }

    /// A held record with one dialable endpoint.
    fn held() -> crate::DirectoryRecord {
        crate::DirectoryRecord {
            endorses: Vec::new(),
            profile: None,
            channels: Vec::new(),
            reach: vec![InstanceAddr {
                node_id: node_id(),
                relay: Some("https://use1-1.relay.n0.iroh.link./".into()),
            }],
            follows: Vec::new(),
            handle_follows: Vec::new(),
            followers: None,
            enc_key: None,
            url: "sia://theirs".into(),
            epoch: 1,
            seen_at: "2026-09-05T00:00:00.000Z".into(),
            packet: None,
        }
    }

    #[test]
    fn an_endpoint_that_says_where_it_is_can_be_dialed() {
        let addr = InstanceAddr {
            node_id: node_id(),
            relay: Some("https://use1-1.relay.n0.iroh.link./".into()),
        };
        let dial = dial_addr(&addr).expect("a well-formed endpoint is dialable");
        // The id survives publish → parse → dial unchanged, which is what makes the
        // published set usable at all.
        assert_eq!(dial.id.to_string(), addr.node_id);
        assert!(dial.addrs.iter().any(|a| a.is_relay()));
    }

    #[test]
    fn an_endpoint_with_no_address_is_not_dialed() {
        // THE point of publishing addresses. Dialing a bare id is the fall-through to a
        // discovery service that carrying the relay URL exists to avoid, so an endpoint
        // that didn't say where it is gets skipped rather than quietly looked up.
        assert!(dial_addr(&InstanceAddr {
            node_id: node_id(),
            relay: None,
        })
        .is_none());
    }

    #[test]
    fn a_malformed_endpoint_is_skipped_rather_than_panicking() {
        // Published coordinates are somebody else's bytes, so neither half can be trusted
        // to parse.
        assert!(dial_addr(&InstanceAddr {
            node_id: "not-a-key".into(),
            relay: Some("https://relay/".into()),
        })
        .is_none());
        assert!(dial_addr(&InstanceAddr {
            node_id: node_id(),
            relay: Some("not a url".into()),
        })
        .is_none());
    }

    /// A CHANNEL READ BY FOLLOWING ITS AUTHOR HAS TARGETS, AS A WATCHED ONE DOES.
    ///
    /// Bob follows alice as a person and watches nothing; her channel is in front of him
    /// because her directory advertises it, his pull loop caches her manifest, and his cache
    /// holds a conversation on one of her posts. Her post is hers to be knocked about, and
    /// john's comment on it is hers to host and john's to be told of. Built from watches alone, these had nobody to knock, and
    /// reached alice only if her crawl happened to read bob.
    #[tokio::test]
    async fn a_channel_read_by_following_its_author_has_targets() {
        const JOHN: &str = "did:dht:john";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        alice.publishes_posts(1).await;
        let k = alice.channel_key();
        let channel = pin_crypto::channel_id(&k);
        bob.set_settings(serde_json::json!({ "handleFollows": [alice.did] }))
            .await;
        // What bob's crawl holds of her: the channel she advertises, with its K.
        crate::discover::record_directory(
            &bob.doc,
            &bob.blobs,
            bob.author_id,
            &bob.app_key,
            &alice.did,
            crate::DirectoryRecord {
                channels: vec![crate::discover::DirectoryChannel {
                    channel_id: channel.clone(),
                    key: pin_crypto::channel_key_to_base64(&k),
                    name: "Alice's".into(),
                    show_on_profile: None,
                    visibility: None,
                }],
                ..held()
            },
        )
        .await;
        // And what his pull loop caches of her channel: her manifest, sealed as she sealed it.
        let manifest = crate::read_record(
            &alice.doc,
            &alice.blobs,
            alice.author_id,
            "channel",
            &channel,
        )
        .await
        .expect("read")
        .expect("her manifest");
        crate::write_record(
            &bob.doc,
            bob.author_id,
            crate::SUB_COLLECTION,
            &channel,
            manifest,
        )
        .await
        .expect("cache");
        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };

        let post = pin_crypto::engagement_subject(&channel, "2026-09-12T00:00:00.000Z");
        let johns: Endorsement = serde_json::from_value(serde_json::json!({
            "kind": "comment",
            "actor": JOHN,
            "subject": post,
            "version": "v1",
            "createdAt": "2026-10-01T00:00:01.000Z",
            "sig": "sig",
            "body": "a remark",
        }))
        .unwrap();
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::THREAD_COLLECTION,
            &pin_derive::thread_rkey(&channel, &post),
            serde_json::to_vec(&pin_engagement::Conversation {
                comments: vec![johns.clone()],
                updated_at: "2026-10-01T00:00:02.000Z".into(),
                withheld: Vec::new(),
            })
            .unwrap(),
        )
        .await
        .unwrap();

        // The table the pass knocks from, asked directly: delivery resolves a person over
        // the real network, so a knock to a real key is not something a test may make.
        let settings = crate::read_settings(&bob.doc, &bob.blobs, bob.author_id, &bob.app_key)
            .await
            .expect("settings");
        let table = targets(&ctx, &settings, &bob.did).await;
        assert_eq!(
            table.hosts.get(&post),
            Some(&alice.did),
            "her post, so a like of it goes to her",
        );
        assert_eq!(
            table.hosts.get(&johns.comment_id()),
            Some(&alice.did),
            "a comment on her post, so a reply to it goes to her",
        );
        assert_eq!(
            table.authors.get(&johns.comment_id()),
            Some(&JOHN.to_string()),
            "and to john, who wrote it",
        );
    }

    /// A RECORD ABOUT A COMMENT IS KNOCKED TO THE HOST AND TO THE COMMENT'S AUTHOR.
    ///
    /// Bob watches alice's channel, and his cache holds a conversation on one of her posts
    /// with a comment by john and one by alice. Bob likes john's comment and replies to it:
    /// both go to alice, whose surface it is, and to john, whom it is about. Bob's like of
    /// alice's own comment goes to her once. An author mark already landed leaves only the
    /// host to try; and an author mark with no record behind it is a withdrawal, knocked to
    /// the author it names.
    ///
    /// The dids do not parse as keys, so every knock fails at resolve without touching the
    /// network — which leaves each step saying whom the pass tried, which is what is under
    /// test.
    #[tokio::test]
    async fn a_record_about_a_comment_goes_to_its_host_and_its_author() {
        const ALICE: &str = "did:dht:alice";
        const JOHN: &str = "did:dht:john";
        const CHANNEL: &str = "alicechannel0001";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        bob.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": CHANNEL,
                "channelKey": pin_crypto::channel_key_to_base64(&[5u8; 32]),
                "didDht": ALICE,
            }],
        }))
        .await;
        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };

        // Only what a conversation's comments are read for: who wrote each, and when.
        let comment = |actor: &str, at: &str| -> Endorsement {
            serde_json::from_value(serde_json::json!({
                "kind": "comment",
                "actor": actor,
                "subject": "postsubject",
                "version": "v1",
                "createdAt": at,
                "sig": "sig",
                "body": "a remark",
            }))
            .unwrap()
        };
        let johns = comment(JOHN, "2026-10-01T00:00:01.000Z");
        let alices = comment(ALICE, "2026-10-01T00:00:02.000Z");
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::THREAD_COLLECTION,
            &pin_derive::thread_rkey(CHANNEL, "postsubject"),
            serde_json::to_vec(&pin_engagement::Conversation {
                comments: vec![johns.clone(), alices.clone()],
                updated_at: "2026-10-01T00:00:03.000Z".into(),
                withheld: Vec::new(),
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let seed = pin_derive::did_dht_seed(&bob.app_key);
        let like = |subject: &str| {
            Endorsement::sign(
                &seed,
                "like",
                subject,
                "v1",
                "2026-10-02T00:00:00.000Z",
                None,
            )
            .unwrap()
        };
        let like_john = like(&johns.comment_id());
        let like_alice = like(&alices.comment_id());
        let reply = Endorsement::sign_comment(
            &seed,
            &johns.comment_id(),
            "v1",
            "2026-10-02T00:00:01.000Z",
            None,
            "agreed",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let like_john_key = pin_derive::endorse_rkey("like", &johns.comment_id());
        let like_alice_key = pin_derive::endorse_rkey("like", &alices.comment_id());
        let reply_key = pin_derive::comment_rkey(&johns.comment_id(), &reply.comment_id());
        for (collection, rkey, record) in [
            (pin_derive::ENDORSE_COLLECTION, &like_john_key, &like_john),
            (pin_derive::ENDORSE_COLLECTION, &like_alice_key, &like_alice),
            (pin_derive::COMMENT_COLLECTION, &reply_key, &reply),
        ] {
            crate::write_record(
                &bob.doc,
                bob.author_id,
                collection,
                rkey,
                serde_json::to_vec(record).unwrap(),
            )
            .await
            .unwrap();
        }

        // A list rather than a set, so a recipient knocked twice shows twice.
        let tried = |outcome: &DeliverOutcome| -> Vec<(String, String)> {
            outcome
                .steps
                .iter()
                .filter(|s| s.result == "unreachable")
                .map(|s| (s.rkey.clone(), s.target.clone().unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        let pair = |rkey: &str, did: &str| (rkey.to_string(), did.to_string());

        let first = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:02.000Z")
            .await
            .unwrap();
        let mut first_tried = tried(&first);
        first_tried.sort();
        let mut expected = vec![
            pair(&like_john_key, ALICE),
            pair(&like_john_key, JOHN),
            pair(&like_alice_key, ALICE),
            pair(&reply_key, ALICE),
            pair(&reply_key, JOHN),
        ];
        expected.sort();
        assert_eq!(
            first_tried, expected,
            "the host and the comment's author, each once, and alice once for her own",
        );

        // John has had the like; alice has not. And a mark to john for a like bob has
        // since taken back.
        let mark = |target: &str, sig: &str| DeliverMark {
            sig: sig.to_string(),
            target: Some(target.to_string()),
        };
        write_mark(
            &ctx,
            pin_derive::DELIVER_AUTHOR_COLLECTION,
            &like_john_key,
            &mark(JOHN, &like_john.sig),
        )
        .await;
        let withdrawn_key = pin_derive::endorse_rkey("pin", &johns.comment_id());
        write_mark(
            &ctx,
            pin_derive::DELIVER_AUTHOR_COLLECTION,
            &withdrawn_key,
            &mark(JOHN, "an old signature"),
        )
        .await;

        let second = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:03.000Z")
            .await
            .unwrap();
        let second_tried = tried(&second);
        assert!(second_tried.contains(&pair(&like_john_key, ALICE)));
        assert!(
            !second_tried.contains(&pair(&like_john_key, JOHN)),
            "the author already has it",
        );
        assert_eq!(
            second.retract_failed, 1,
            "the withdrawal is tried at the author the mark names, and stays to be tried again",
        );
    }

    /// A REPLY ON A CHANNEL THIS IDENTITY DOES NOT READ GOES TO THE POST'S AUTHOR.
    ///
    /// Bob commented on alice's post and replies to his own comment. He neither reads her
    /// channel nor caches its conversation, so nothing he holds names the host of the comment
    /// he is replying under — but the reply names the post it is under, signed, and alice is
    /// that post's author. She publishes the conversation, so without the knock the reply is
    /// seen by bob alone.
    #[tokio::test]
    async fn a_reply_goes_to_the_author_of_the_post_it_is_under() {
        const ALICE: &str = "did:dht:alice";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        bob.set_settings(serde_json::json!({})).await;
        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };

        let seed = pin_derive::did_dht_seed(&bob.app_key);
        let post = pin_engagement::SubjectRef {
            did_dht: ALICE.into(),
            channel_id: "alicechannel0001".into(),
            published_at: Some("2026-10-01T00:00:00.000Z".into()),
            attachment: None,
        };
        let parent_subject = pin_crypto::comment_subject(&bob.did, "2026-10-01T00:00:01.000Z");
        let reply = Endorsement::sign_comment_under(
            &seed,
            post,
            &parent_subject,
            "v1",
            "2026-10-02T00:00:01.000Z",
            None,
            "and another thing",
            Vec::new(),
            Vec::new(),
        )
        .unwrap();
        let reply_key = pin_derive::comment_rkey(&parent_subject, &reply.comment_id());
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::COMMENT_COLLECTION,
            &reply_key,
            serde_json::to_vec(&reply).unwrap(),
        )
        .await
        .unwrap();

        let outcome = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:02.000Z")
            .await
            .unwrap();
        let step = outcome
            .steps
            .iter()
            .find(|s| s.rkey == reply_key)
            .expect("the reply was looked at");
        assert_eq!(
            (step.target.as_deref(), step.result),
            (Some(ALICE), "unreachable"),
            "knocked at alice, the post's author (her did does not resolve here)",
        );
        assert_eq!(outcome.no_target, 0);
    }

    #[test]
    fn a_member_list_decides_whom_a_sealed_comment_may_name() {
        let list = |dids: &[&str]| -> Result<Option<HashSet<String>>, String> {
            Ok(Some(dids.iter().map(|d| d.to_string()).collect()))
        };
        assert_eq!(
            by_members("did:dht:m", &list(&["did:dht:m"])),
            Audience::Tell
        );
        assert_eq!(
            by_members("did:dht:x", &list(&["did:dht:m"])),
            Audience::Withhold
        );
        assert_eq!(
            by_members("did:dht:x", &Ok(None)),
            Audience::Withhold,
            "no list to read is no way to confirm them",
        );
        assert_eq!(
            by_members("did:dht:x", &Err("unreachable".into())),
            Audience::Later,
            "a list that would not read decides nothing",
        );
    }

    /// A COMMENT GOES TO EVERYBODY IT NAMES, A SEALED ONE ONLY TO ITS AUDIENCE, AND A
    /// WITHDRAWAL FOLLOWS IT.
    ///
    /// Bob comments in the clear naming carol, john, alice (the host) and himself: carol and
    /// john are each knocked; alice hears as the host and her mention is marked rather than
    /// knocked twice; bob is nobody to tell. A comment sealed under alice's channel names
    /// john, who has commented there, and dave, whom nothing held confirms — and with no
    /// Sia to read the follower list, dave is asked about again next pass rather than
    /// decided. One sealed under a channel bob neither owns nor belongs to names dave, who
    /// is withheld once and for good.
    #[tokio::test]
    async fn a_comment_goes_to_whom_it_names_and_a_sealed_one_to_its_audience() {
        const ALICE: &str = "did:dht:alice";
        const CAROL: &str = "did:dht:carol";
        const JOHN: &str = "did:dht:john";
        const DAVE: &str = "did:dht:dave";
        const EVE: &str = "did:dht:eve";
        const CHANNEL: &str = "alicechannel0001";
        const AT: &str = "2026-10-01T00:00:00.000Z";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        bob.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": CHANNEL,
                "channelKey": pin_crypto::channel_key_to_base64(&[5u8; 32]),
                "didDht": ALICE,
            }],
        }))
        .await;
        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };

        // John has commented in alice's channel, which is what bob can see of its audience.
        let johns: Endorsement = serde_json::from_value(serde_json::json!({
            "kind": "comment",
            "actor": JOHN,
            "subject": "postsubject",
            "version": "v1",
            "createdAt": AT,
            "sig": "sig",
            "body": "a remark",
        }))
        .unwrap();
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::THREAD_COLLECTION,
            &pin_derive::thread_rkey(CHANNEL, "postsubject"),
            serde_json::to_vec(&pin_engagement::Conversation {
                comments: vec![johns],
                updated_at: AT.into(),
                withheld: Vec::new(),
            })
            .unwrap(),
        )
        .await
        .unwrap();

        let seed = pin_derive::did_dht_seed(&bob.app_key);
        let naming = |dids: &[&str]| -> Vec<pin_engagement::Facet> {
            dids.iter()
                .map(|did| pin_engagement::Facet {
                    index: pin_engagement::FacetIndex {
                        byte_start: 0,
                        byte_end: 1,
                    },
                    features: vec![pin_engagement::MentionFeature {
                        type_: pin_engagement::FEATURE_MENTION.into(),
                        did: did.to_string(),
                        handle: None,
                    }],
                })
                .collect()
        };
        let on_alices = |at: &str| pin_engagement::SubjectRef {
            did_dht: ALICE.into(),
            channel_id: CHANNEL.into(),
            published_at: Some(at.into()),
            attachment: None,
        };
        let write = |record: Endorsement, sealed: Option<&'static str>| {
            let doc = bob.doc.clone();
            let author = bob.author_id;
            async move {
                let rkey = pin_derive::comment_rkey(&record.subject, &record.comment_id());
                if let Some(channel) = sealed {
                    crate::write_record(
                        &doc,
                        author,
                        pin_derive::COMMENT_SEAL_COLLECTION,
                        &rkey,
                        serde_json::to_vec(&serde_json::json!({ "channelID": channel })).unwrap(),
                    )
                    .await
                    .unwrap();
                }
                crate::write_record(
                    &doc,
                    author,
                    pin_derive::COMMENT_COLLECTION,
                    &rkey,
                    serde_json::to_vec(&record).unwrap(),
                )
                .await
                .unwrap();
                (rkey, record)
            }
        };
        let comment = |at: &str, reference, names: &[&str]| {
            Endorsement::sign_comment(
                &seed,
                &match &reference {
                    Some(_) => pin_crypto::engagement_subject(CHANNEL, at),
                    None => pin_crypto::engagement_subject("elsewhere0000001", at),
                },
                "v1",
                "2026-10-02T00:00:00.000Z",
                reference,
                "x",
                Vec::new(),
                naming(names),
            )
            .unwrap()
        };
        let (clear_key, clear) = write(
            comment(
                "2026-09-01T00:00:01.000Z",
                Some(on_alices("2026-09-01T00:00:01.000Z")),
                &[CAROL, JOHN, ALICE, bob.did.as_str()],
            ),
            None,
        )
        .await;
        let (sealed_key, _) = write(
            comment(
                "2026-09-01T00:00:02.000Z",
                Some(on_alices("2026-09-01T00:00:02.000Z")),
                &[JOHN, DAVE],
            ),
            Some(CHANNEL),
        )
        .await;
        let (foreign_key, _) = write(
            comment("2026-09-01T00:00:03.000Z", None, &[DAVE]),
            Some("somebodyschannel"),
        )
        .await;

        let tried = |outcome: &DeliverOutcome, result: &str| -> Vec<(String, String)> {
            let mut out: Vec<_> = outcome
                .steps
                .iter()
                .filter(|s| s.result == result)
                .map(|s| (s.rkey.clone(), s.target.clone().unwrap_or_default()))
                .collect();
            out.sort();
            out
        };
        let pair = |rkey: &str, did: &str| (rkey.to_string(), did.to_string());

        let first = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:01.000Z")
            .await
            .unwrap();
        let mut knocked = vec![
            pair(&clear_key, ALICE),
            pair(&clear_key, CAROL),
            pair(&clear_key, JOHN),
            pair(&sealed_key, ALICE),
            pair(&sealed_key, JOHN),
        ];
        knocked.sort();
        assert_eq!(
            tried(&first, "unreachable"),
            knocked,
            "everybody named once, alice once as the host"
        );
        assert_eq!(tried(&first, "withheld"), vec![pair(&foreign_key, DAVE)]);
        assert_eq!(tried(&first, "unconfirmed"), vec![pair(&sealed_key, DAVE)]);

        let second = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:02.000Z")
            .await
            .unwrap();
        assert_eq!(second.withheld, 0, "a withheld mention is decided once");
        assert_eq!(
            second.unconfirmed, 1,
            "an unconfirmed one is asked about again"
        );

        // Carol had the comment; eve had an earlier one that named her and this one does not.
        let (clear_subject, clear_id) = pin_derive::parse_comment_rkey(&clear_key).unwrap();
        for did in [CAROL, EVE] {
            write_mark(
                &ctx,
                pin_derive::COMMENT_DELIVER_MENTION_COLLECTION,
                &pin_derive::comment_log_rkey(clear_subject, clear_id, did),
                &DeliverMark {
                    sig: clear.sig.clone(),
                    target: Some(did.to_string()),
                },
            )
            .await;
        }
        let third = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:03.000Z")
            .await
            .unwrap();
        assert_eq!(
            third.retract_failed, 1,
            "eve, no longer named, is told it was taken back — and carol, still named, is not",
        );

        crate::delete_record(
            &bob.doc,
            bob.author_id,
            pin_derive::COMMENT_COLLECTION,
            &clear_key,
        )
        .await
        .unwrap();
        let fourth = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:04.000Z")
            .await
            .unwrap();
        assert_eq!(
            fourth.retract_failed, 3,
            "the withdrawn comment is taken back from carol and eve, and from alice, whose \
             mention was marked",
        );
    }

    /// A POST POINTS EVERYBODY IT NAMES AT ITSELF, A MEMBERS-ONLY ONE ITS MEMBERS ONLY, AND
    /// THEY ARE TOLD TO LOOK AGAIN ONLY ON SIGHT OF THE MENTION GONE.
    ///
    /// Bob posts in a public channel naming carol and himself, and in a private one naming
    /// dave, a member, and eve, who is not. Carol and dave are pointed at their posts; bob is
    /// nobody to tell, and eve would learn the private channel exists. Once carol's mention is
    /// edited out she is told to look again — and when the private channel's manifest will
    /// not open, dave is not, since that says nothing about what is in it.
    #[tokio::test]
    async fn a_post_points_whom_it_names_at_itself_and_recalls_on_sight() {
        const CAROL: &str = "did:dht:carol";
        const DAVE: &str = "did:dht:dave";
        const EVE: &str = "did:dht:eve";
        const PUB: [u8; 32] = [11u8; 32];
        const PRIV: [u8; 32] = [12u8; 32];
        const AT: &str = "2026-10-01T00:00:01.000Z";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        let owned = |k: &[u8; 32], visibility: &str| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "channelKey": pin_crypto::channel_key_to_base64(k),
                "name": "mine",
                "createdAt": AT,
                "visibility": visibility,
            })
        };
        bob.set_settings(serde_json::json!({
            "myChannels": [owned(&PUB, "public"), owned(&PRIV, "private")],
        }))
        .await;
        let seat = pin_channel::tree::Seat {
            id: "0d2563529303cbd20a35eb16da1e4c0a".into(),
            did: DAVE.into(),
            enc_key: "key".into(),
            leaf: 0,
            added_at: AT.into(),
            removed_at: None,
        };
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::MEMBERS_COLLECTION,
            &pin_derive::member_rkey(&pin_crypto::channel_id(&PRIV), &seat.id),
            serde_json::to_vec(&seat).unwrap(),
        )
        .await
        .unwrap();

        let publish = |k: [u8; 32], named: Vec<&'static str>| {
            let doc = bob.doc.clone();
            let author = bob.author_id;
            let app_key = bob.app_key;
            async move {
                let facets: Vec<_> = named
                    .iter()
                    .map(|did| {
                        serde_json::json!({
                            "index": { "byteStart": 0, "byteEnd": 1 },
                            "features": [{ "$type": "pin.mention", "did": did }],
                        })
                    })
                    .collect();
                let json = serde_json::json!({
                    "version": 1,
                    "name": "mine",
                    "description": "",
                    "authorPubkey": "",
                    "publishedAt": AT,
                    "items": [{
                        "id": "obj", "itemURL": "sia://post", "type": "text", "title": "",
                        "summary": "x", "publishedAt": AT, "mimeType": "text/plain",
                        "byteSize": 1, "facets": facets,
                    }],
                })
                .to_string();
                let blob = pin_channel::seal(
                    &pin_channel::author_sealing(&app_key, &k),
                    pin_channel::Kind::Manifest,
                    json.as_bytes(),
                )
                .unwrap();
                crate::write_record(
                    &doc,
                    author,
                    crate::own_manifest::OWN_MANIFEST_COLLECTION,
                    &pin_crypto::channel_id(&k),
                    blob.into_bytes(),
                )
                .await
                .unwrap();
            }
        };
        // "SELF" stands in for bob's own did: the pass is run as "SELF" below, so a post
        // naming it names bob.
        publish(PUB, vec![CAROL, "SELF"]).await;
        publish(PRIV, vec![DAVE, EVE]).await;
        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };
        let key = |k: &[u8; 32], did: &str| {
            let channel = pin_crypto::channel_id(k);
            pin_derive::mention_rkey(&channel, &pin_crypto::engagement_subject(&channel, AT), did)
        };
        let tried = |outcome: &DeliverOutcome| -> Vec<(String, String)> {
            let mut out: Vec<_> = outcome
                .steps
                .iter()
                .filter(|s| s.result == "unreachable")
                .map(|s| (s.rkey.clone(), s.target.clone().unwrap_or_default()))
                .collect();
            out.sort();
            out
        };

        let first = deliver_once(&ctx, "SELF", "2026-10-02T00:00:01.000Z")
            .await
            .unwrap();
        let mut expected = vec![
            (key(&PUB, CAROL), CAROL.to_string()),
            (key(&PRIV, DAVE), DAVE.to_string()),
        ];
        expected.sort();
        assert_eq!(tried(&first), expected, "carol and dave; not bob, not eve");
        assert_eq!(first.mentions_unreachable, 2);

        // As if both had landed.
        for (k, did) in [(&PUB, CAROL), (&PRIV, DAVE)] {
            let post = pin_engagement::SubjectRef {
                did_dht: "SELF".into(),
                channel_id: pin_crypto::channel_id(k),
                published_at: Some(AT.into()),
                attachment: None,
            };
            crate::write_record(
                &bob.doc,
                bob.author_id,
                pin_derive::MENTION_DELIVER_COLLECTION,
                &key(k, did),
                serde_json::to_vec(&post).unwrap(),
            )
            .await
            .unwrap();
        }
        let settled = deliver_once(&ctx, "SELF", "2026-10-02T00:00:02.000Z")
            .await
            .unwrap();
        assert_eq!(
            (settled.mentions_unreachable, settled.mentions_recall_failed),
            (0, 0),
            "nobody is pointed twice"
        );

        publish(PUB, vec![]).await;
        crate::write_record(
            &bob.doc,
            bob.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &pin_crypto::channel_id(&PRIV),
            b"will not open".to_vec(),
        )
        .await
        .unwrap();
        let edited = deliver_once(&ctx, "SELF", "2026-10-02T00:00:03.000Z")
            .await
            .unwrap();
        assert_eq!(
            edited.mentions_recall_failed, 1,
            "carol is told to look again; dave is not, his channel's manifest unread",
        );
    }

    /// A GESTURE ON A POST IN A CHANNEL THIS IDENTITY OWNS IS ITS OWN, AT EVERY TIER.
    ///
    /// Publishing pins the post on its author's behalf. On a public channel that pin carries
    /// the author's did as its reference; on a private one it carries none, by design, so
    /// the subject is all there is to find its host by. Bob's own private post must read as
    /// his, or the pass reports nobody to tell and comes back every retry, forever.
    #[tokio::test]
    async fn a_pin_of_an_own_private_post_is_own() {
        const PRIV: [u8; 32] = [13u8; 32];
        const AT: &str = "2026-10-01T00:00:01.000Z";
        let world = crate::testnet::World::new();
        let bob = crate::testnet::Identity::new(&world, 1).await;
        let channel = pin_crypto::channel_id(&PRIV);
        bob.set_settings(serde_json::json!({
            "myChannels": [{
                "channelID": channel,
                "channelKey": pin_crypto::channel_key_to_base64(&PRIV),
                "name": "mine",
                "createdAt": AT,
                "visibility": "private",
            }],
        }))
        .await;
        let json = serde_json::json!({
            "version": 1,
            "name": "mine",
            "description": "",
            "authorPubkey": "",
            "publishedAt": AT,
            "items": [{
                "id": "obj", "itemURL": "sia://post", "type": "text", "title": "",
                "summary": "x", "publishedAt": AT, "mimeType": "text/plain", "byteSize": 1,
            }],
        })
        .to_string();
        let blob = pin_channel::seal(
            &pin_channel::author_sealing(&bob.app_key, &PRIV),
            pin_channel::Kind::Manifest,
            json.as_bytes(),
        )
        .unwrap();
        crate::write_record(
            &bob.doc,
            bob.author_id,
            crate::own_manifest::OWN_MANIFEST_COLLECTION,
            &channel,
            blob.into_bytes(),
        )
        .await
        .unwrap();

        let subject = pin_crypto::engagement_subject(&channel, AT);
        let seed = pin_derive::did_dht_seed(&bob.app_key);
        let pin = Endorsement::sign(&seed, "pin", &subject, "v1", AT, None).unwrap();
        assert!(
            pin.reference.is_none(),
            "a private post's pin names no author"
        );
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey("pin", &subject),
            serde_json::to_vec(&pin).unwrap(),
        )
        .await
        .unwrap();

        let ctx = DeliverContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            endpoint: iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .expect("bind"),
            app_key: bob.app_key,
            sia: None,
        };
        let out = deliver_once(&ctx, &bob.did, "2026-10-02T00:00:01.000Z")
            .await
            .unwrap();
        assert_eq!(
            (out.no_target, out.own),
            (0, 1),
            "bob's own post, so nobody to tell"
        );
    }
}
