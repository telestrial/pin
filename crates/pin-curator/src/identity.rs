//! Publish this identity's public coordinates: who I am, and where to reach me.
//!
//! One packet under the did:dht key, carrying three things a visitor needs:
//!   `_dir`  — a pointer to the directory blob on Sia (profile, advertised channels
//!             with their keys, public follows). Public by capability: the blob isn't
//!             app-encrypted, and the Sia share URL's own fragment is what gates it.
//!   `_ns`   — this identity's doc namespace, so a peer knows which doc to sync.
//!   `_iroh` — every live endpoint this identity can be dialed at.
//!
//! The directory also points at a second blob holding this identity's comments. They live
//! apart from it because of size: an endorsement is a few hundred bytes and stays there,
//! while a comment carries its words inline, and this blob is fetched to draw a display
//! name in a feed row. One extra Sia read buys it, and it lands on the crawl rather than on
//! anything a screen waits for.
//!
//! ONE writer, which is the point. This used to be two: the Curator published
//! `_iroh`/`_ns` once at startup, and a React effect published `_dir` a few seconds
//! later — as a whole-packet overwrite, so on desktop the Curator's half was erased
//! almost every session. Neither writer could see the other's contribution. Now all
//! three parts come out of the doc, which every instance of this identity syncs, so
//! whichever instance publishes publishes the whole truth.
//!
//! And on a cadence rather than once, because a pkarr record ages off Mainline: an
//! identity nobody republishes stops resolving, exactly like a channel's locator does.
//!
//! What the Curator does NOT do here is interpret. Profile, follows and handle-follows
//! are copied out of settings as opaque JSON — it has no opinion about their shape, so
//! it cannot corrupt them, and the fields stay owned by the code that writes them.

use std::sync::Arc;
use std::time::Duration;

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, engine::LiveEvent, AuthorId};
use n0_future::StreamExt as _;
use pin_derive::PUBLISHED_COLLECTION;

use crate::{live_instances, read_record, read_settings, PublishedState, SettingsView};

/// The directory document's schema version. Must match `DIRECTORY_DOC_VERSION` in
/// `src/core/identityDoc.ts` — a reader checks it and rejects anything else.
///
/// 3 added `endorsements`; 4 added `commentsURL`. A reader is strict about this, so old
/// published directories stop resolving until their author republishes — which every
/// identity's own loop does within one cadence.
pub const DIRECTORY_DOC_VERSION: u32 = 4;

/// The comments blob's schema version, checked by whoever downloads it.
pub const COMMENTS_DOC_VERSION: u32 = 1;

/// TXT prefixes in the published packet.
pub(crate) const DIR_PREFIX: &str = "_dir";
const NS_PREFIX: &str = "_ns";
pub(crate) const IROH_PREFIX: &str = "_iroh";

/// Where this identity's directory publish state lives, so the superseded blob gets
/// reclaimed like any other supersede.
pub(crate) const DIRECTORY_RKEY: &str = "directory";

/// Where the comments blob's publish state lives. Its own rkey, so the two blobs supersede
/// independently: a comment written while the profile stands still replaces one object.
const COMMENTS_RKEY: &str = "comments";

/// How many endpoints to advertise.
///
/// A whole packet is ~1000 bytes and the directory pointer needs most of it, so the set is
/// bounded. Lower than it was, because an endpoint now carries its relay URL as well as
/// its id and costs roughly three times as much room — a worthwhile trade, since an id
/// alone names an endpoint without locating it and dialing it would fall through to a
/// discovery service we'd rather not depend on.
///
/// Three is generous for what an identity actually runs at once: a desktop, a phone, a
/// tab. `live_instances` orders always-on endpoints first, so truncation drops the ones a
/// peer was least likely to reach anyway.
///
/// Measured, not estimated: against the longest realistic directory pointer this comes to
/// 821 bytes, four still fits, and five does not. The one spare slot is deliberate — the
/// worst case below is the worst case we know of, and a packet that stops signing takes an
/// identity's whole coordinate set off the DHT rather than just its last endpoint.
const MAX_ENDPOINTS: usize = 3;

/// How old the packet last published may get before an unchanged one is published again.
///
/// A publish has two jobs. Saying something new happens whenever the records move. The other
/// is staying findable: a DHT node drops a record about two hours after it was stored
/// (BEP44's figure, not measured here), and the nodes holding it come and go, so a record
/// grows harder to find before any copy expires. Half an hour fits several republishes into
/// that window, which also covers one that landed on too few nodes. Waits restart on every
/// wake, so the gap between two refreshes can approach twice this.
const REPUBLISH_AFTER_SECS: u64 = 30 * 60;

/// Everything a publish pass needs.
pub struct IdentityContext {
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    /// A connected Sia session — the directory blob is uploaded before the pointer to
    /// it is published, so a pass over a disconnected session simply fails and retries.
    pub sia: Arc<pin_sia::Session>,
    /// The Sia AppKey: the settings key, the publish-state key, and the did:dht
    /// identity key all derive from it.
    pub app_key: [u8; 32],
    /// This identity's doc namespace id, published as `_ns`.
    pub namespace_id: String,
    /// What this loop waits on to be asked for the directory, and how a pass asks delivery
    /// for the follows it signs.
    pub asks: crate::Asks,
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IdentityOutcome {
    /// Whether the directory blob was re-uploaded (its content changed).
    pub uploaded: bool,
    /// Whether the DHT holds this pass's packet: published now, or published earlier by this
    /// process with the same records and recently enough to stand (see `unchanged`).
    pub published: bool,
    /// Whether the publish was skipped because the packet last published says the same and
    /// is younger than `REPUBLISH_AFTER_SECS`.
    pub unchanged: bool,
    /// Endpoints advertised in this packet.
    pub endpoints: usize,
    /// Of those, how many say WHERE they are rather than only who they are.
    ///
    /// A peer skips an endpoint with no address — dialing a bare id is the fall-through to
    /// a discovery service we don't want to depend on — so a packet advertising endpoints
    /// but none of them dialable is one nobody can knock at. Reported because the two look
    /// identical from outside, and the difference is whether anyone can reach this
    /// identity at all.
    pub dialable: usize,
    /// Whether there was nothing to advertise, so nothing was published.
    pub empty: bool,
    /// Whether the comments blob was re-uploaded. Its own flag because it supersedes on its
    /// own schedule: a comment written while the profile stands still moves this and not
    /// `uploaded`, and vice versa.
    pub comments_uploaded: bool,
    /// What minting comment bodies into objects of their own did.
    pub bodies: crate::comments::MintOutcome,
    /// Comments left out of the blob because the channel they are about is not public and no
    /// key for it is held here any more — an unsubscribe, in practice.
    ///
    /// Reported rather than swallowed, and left out rather than published: this blob is
    /// world-readable, so falling back to the clear would publish the one thing the seal
    /// exists to withhold. The cost is that the host's next crawl reads the comment as taken
    /// down, which is recoverable — it comes back the moment the key does.
    pub comments_unsealable: usize,
    /// Follows signed into records this pass, and withdrawn — see `reconcile_follows`.
    pub follows_written: usize,
    pub follows_withdrawn: usize,
    /// Private channels this identity is a member of and watches whose standing this pass
    /// could not settle — their manifest not cached yet — so their follow waits. Keeps the
    /// loop off its slow cadence: the cache lands on the pull loop's next pass, and nothing
    /// about that write wakes this loop.
    pub follows_unsettled: usize,
    /// Pin endorsements signed this pass, and withdrawn — see
    /// `pins::reconcile_endorsements`.
    pub pins_written: usize,
    pub pins_withdrawn: usize,
}

/// One advertised public channel: enough for a resolver to read it — the channelID
/// plus its key K, which is shareable by definition for a public channel.
///
/// The same type the crawl parses somebody else's directory into, shared rather than
/// re-declared: this is one side of a wire contract whose other side is `discover`, so two
/// definitions could disagree about a field name with nothing to catch it — which is the
/// one class of mistake neither compiler here can see.
use crate::discover::DirectoryChannel;

/// The directory document, byte-compatible with what the frontend published before it.
///
/// Field names and presence are asserted against captured output rather than derived:
/// `profile` is written as an explicit `null` when absent (not omitted), while the
/// optional members inside it ARE omitted, because that's what `JSON.stringify` does
/// with `undefined`. A reader that expects one and gets the other sees a different
/// document.
#[derive(serde::Serialize)]
struct DirectoryDoc {
    version: u32,
    /// Opaque: copied out of settings untouched. The Curator publishes a profile; it
    /// doesn't own its shape.
    profile: Option<serde_json::Value>,
    channels: Vec<DirectoryChannel>,
    /// Opaque, as above.
    follows: Vec<serde_json::Value>,
    #[serde(rename = "handleFollows")]
    handle_follows: Vec<String>,
    /// What this identity has endorsed — one signed record each, verbatim.
    ///
    /// World-readable, which auditability requires rather than merely permits: a third
    /// party cannot check a count whose backing records they are not allowed to read. And
    /// it rides in the directory because a crawl fetches that blob anyway, so endorsements
    /// cost no extra round trip; a separate object would double the crawl's Sia reads,
    /// which are the slow part.
    ///
    /// CURRENT endorsements only. Withdrawing removes the record rather than appending a
    /// tombstone, so this stays bounded — a lifetime's history would sit in a blob that
    /// gets fetched to draw a display name in a feed row. The cost is that the backing set
    /// is provably the live one and never the historical one, which is what a count shows
    /// anyway.
    #[serde(default)]
    endorsements: Vec<serde_json::Value>,
    /// Where this identity's comments are, when there are any.
    ///
    /// A pointer rather than the records, on the size argument in the module docs. Absent
    /// while nothing has been commented, which is also what makes the extra read
    /// conditional: a crawl fetches this blob for everyone and the comments blob only for
    /// identities that have written some.
    #[serde(
        rename = "commentsURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    comments_url: Option<String>,
    /// How many people follow this identity as a PERSON, as this identity folded it: the
    /// tally, with its set root and a sample of who — the receipts a count is shown with.
    ///
    /// Here because the directory is the person's own public face, the way a channel's
    /// follow tally sits in that channel's doc. Absent while nobody follows, and optional
    /// so every reader that predates it goes on reading the blob unchanged. Opaque, like
    /// the endorsements: the shape is pin-engagement's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    followers: Option<serde_json::Value>,
    /// This identity's X25519 encryption key, base64: what a box meant for it is sealed to —
    /// an invitation to a channel only its members may read, an answer to a request to join
    /// one.
    ///
    /// Derived from the AppKey, so every device publishes the same one. Optional so every
    /// reader that predates it goes on reading the blob unchanged, and NOT something to say
    /// on its own (see `has_anything`): an identity that has published nothing does not
    /// announce itself merely to be sealed to.
    #[serde(rename = "encKey", default, skip_serializing_if = "Option::is_none")]
    enc_key: Option<String>,
    /// Invitations to this identity's members-only channels, each a box sealed to its
    /// invitee, base64.
    ///
    /// The FLOOR for an invitation: it is also knocked to its invitee, and this is how one
    /// who could not be reached finds it anyway — by reading this blob, which any reader of
    /// this identity does. Anyone can see how many there are; only an invitee can open
    /// theirs, or tell whose any other is. Absent while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    invites: Vec<String>,
    /// Denials of requests to read this identity's private channels, each a box sealed to
    /// its asker, base64 — the floor under a knock, as invitations are. Only while the
    /// request they answer still stands. Absent while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    denials: Vec<String>,
    #[serde(rename = "updatedAt")]
    updated_at: String,
}

/// The advertised public channels, in the order settings lists them.
///
/// Advertised means: public visibility, and not explicitly unclaimed. Obscure channels
/// are ABSENT by construction — they're reachable only through their own K-derived
/// locator, so resolving an identity must never enumerate them. A channel whose
/// visibility settings doesn't record is treated the same way: unknown is not public.
///
/// Everything this needs is in the settings record. It used to open each owned
/// channel's manifest out of a `channel/<id>` doc record to read two fields, but
/// visibility is sticky at creation and the name is kept in step by the edit path, so
/// both are facts settings already holds — and that record existed for no other reader.
fn advertised_channels(settings: &SettingsView) -> Vec<DirectoryChannel> {
    settings
        .my_channels
        .iter()
        .filter(|owned| {
            matches!(
                owned.visibility.as_deref(),
                Some("public") | Some("private")
            )
        })
        .map(|owned| DirectoryChannel {
            channel_id: owned.channel_id.clone(),
            key: owned.channel_key.clone(),
            name: owned.name.clone(),
            // Carried only when the author has turned it off, so the ordinary channel
            // costs the blob nothing.
            show_on_profile: match owned.show_on_profile {
                Some(false) => Some(false),
                _ => None,
            },
            // Named only when private, so a public entry reads exactly as it always has.
            visibility: (owned.visibility.as_deref() == Some("private"))
                .then(|| "private".to_string()),
        })
        .collect()
}

/// Keep one signed `follow` record per follow, derived from settings and memberships.
///
/// A follow lives in the FOLLOWER's settings and nothing writes into the followed identity's
/// scope, so without a record that can be knocked, being followed is invisible to the person
/// followed unless their crawl happens to reach the follower. The record is what delivery
/// knocks and what the followed person folds into a count, one to one with the thing
/// followed: a channel-follow names the channel, a person-follow names the person.
///
/// A PRIVATE channel is followed by being a member of it and watching it: there, following
/// and membership are one relation, so the follow is derived from the membership rather
/// than from `settings.follows`, whose edges are published in the clear and would publish
/// the member list. Its record is the same channel-follow as a public one, and is published
/// sealed — see `FOLLOW_SEAL_COLLECTION`.
///
/// THE ONLY WRITER of `follow:` records, which is what lets it delete as well as fill: a
/// derived record with one authority can be reconciled against its truth, and settings is
/// read whole or not at all. Watches are private and never become one. A deletion is picked
/// up by delivery as a withdrawal to knock, and runs here because this loop waits on the
/// doc restore — so a tab never withdraws a follow its restore had yet to put back.
///
/// A follow whose standing cannot be read this pass is neither written nor withdrawn. That
/// matters most for a private one, because withdrawing it is leaving: the author removes the
/// seat when the follow goes.
///
/// A record already held is left alone rather than re-signed, so `createdAt` stays when the
/// follow was made and nothing rewrites itself every pass.
async fn reconcile_follows(
    ctx: &IdentityContext,
    settings: &SettingsView,
    now_iso: &str,
) -> (usize, usize, usize) {
    use pin_engagement::{Endorsement, KIND_FOLLOW};
    use std::collections::{BTreeMap, BTreeSet};

    enum Follow<'a> {
        Channel { author: &'a str, channel: &'a str },
        Person(&'a str),
        Member(MemberFollow),
    }

    let mut wanted: BTreeMap<String, Follow> = BTreeMap::new();
    for f in &settings.follows {
        let (Some(author), Some(channel)) = (
            f.get("didDht").and_then(|v| v.as_str()),
            f.get("channelID").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        wanted.insert(
            pin_derive::endorse_rkey(KIND_FOLLOW, channel),
            Follow::Channel { author, channel },
        );
    }
    for did in &settings.handle_follows {
        wanted.insert(
            pin_derive::endorse_rkey(KIND_FOLLOW, did),
            Follow::Person(did),
        );
    }
    // After the public edges, so a private channel's follow is the sealed one whatever a
    // stale edge says.
    let (private, unsettled) = match member_follows(ctx, settings).await {
        Ok((private, unsettled)) => (private, Some(unsettled)),
        // Memberships that will not list say nothing about which follows are private, so
        // nothing is withdrawn on this pass at all.
        Err(_) => (Vec::new(), None),
    };
    for follow in private {
        wanted.insert(
            pin_derive::endorse_rkey(KIND_FOLLOW, &follow.channel),
            Follow::Member(follow),
        );
    }

    let Ok(held) = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::ENDORSE_COLLECTION).await
    else {
        // A listing that fails says nothing about what is held, so nothing is written or
        // withdrawn on it.
        return (0, 0, 0);
    };
    let held: BTreeSet<String> = held
        .into_iter()
        .filter(|r| pin_derive::parse_endorse_rkey(r).is_some_and(|(k, _)| k == KIND_FOLLOW))
        .collect();

    let seed = pin_derive::did_dht_seed(&ctx.app_key);
    let mut written = 0;
    for (rkey, follow) in &wanted {
        if held.contains(rkey) {
            // Held already. A private one still needs its seal, which a pass that stopped
            // between the two writes would have left missing.
            if let Follow::Member(follow) = follow {
                ensure_follow_seal(ctx, rkey, follow).await;
            }
            continue;
        }
        let signed = match follow {
            Follow::Channel { author, channel } => {
                Endorsement::sign_channel_follow(&seed, author, channel, now_iso)
            }
            Follow::Person(did) => Endorsement::sign_person_follow(&seed, did, now_iso),
            Follow::Member(f) => {
                Endorsement::sign_channel_follow(&seed, &f.author, &f.channel, now_iso)
            }
        };
        let Ok(record) = signed else { continue };
        let Ok(bytes) = serde_json::to_vec(&record) else {
            continue;
        };
        // The seal before the record, so a private follow is never published in the clear.
        if let Follow::Member(follow) = follow {
            if write_follow_seal(ctx, rkey, follow, &record.sig, &bytes)
                .await
                .is_err()
            {
                continue;
            }
        }
        if crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::ENDORSE_COLLECTION,
            rkey,
            bytes,
        )
        .await
        .is_ok()
        {
            written += 1;
        }
    }
    let keep = |rkey: &str| {
        wanted.contains_key(rkey)
            || match &unsettled {
                Some(unsettled) => pin_derive::parse_endorse_rkey(rkey)
                    .is_some_and(|(_, subject)| unsettled.contains(subject)),
                // Nothing is known about which held follows are private.
                None => true,
            }
    };
    let mut withdrawn = 0;
    for rkey in held.iter().filter(|r| !keep(r)) {
        if crate::delete_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::ENDORSE_COLLECTION,
            rkey,
        )
        .await
        .is_ok()
        {
            withdrawn += 1;
        }
    }
    // A seal whose follow is gone and not wanted back. After the records, so a seal never
    // goes before the follow it covers.
    if let (Ok(seals), Ok(remaining)) = (
        crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::FOLLOW_SEAL_COLLECTION).await,
        crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::ENDORSE_COLLECTION).await,
    ) {
        for rkey in seals {
            if !wanted.contains_key(&rkey) && !remaining.contains(&rkey) {
                let _ = crate::delete_record(
                    &ctx.doc,
                    ctx.author_id,
                    pin_derive::FOLLOW_SEAL_COLLECTION,
                    &rkey,
                )
                .await;
            }
        }
    }
    let unsettled_count = unsettled.as_ref().map_or(0, |u| u.len());
    (written, withdrawn, unsettled_count)
}

/// A members-only channel this identity follows: whose channel it is, and the key its follow
/// is sealed to.
struct MemberFollow {
    channel: String,
    author: String,
    author_enc_key: [u8; 32],
}

/// The members-only channels this identity follows — every one it is seated in and watches —
/// and the channels whose standing this pass could not settle.
///
/// Private and Secret alike: a seat exists only in a members-only channel, and on both a
/// member's follow is visible to every member (John, 2026-10-13), so being seated and watching
/// IS following and nothing about the channel has to be read to say so. A membership whose
/// author's key will not decode is UNSETTLED rather than not followed, since withdrawing its
/// follow would be leaving it.
async fn member_follows(
    ctx: &IdentityContext,
    settings: &SettingsView,
) -> Result<(Vec<MemberFollow>, std::collections::BTreeSet<String>), String> {
    let mut follows = Vec::new();
    let mut unsettled = std::collections::BTreeSet::new();
    for (channel, membership) in
        crate::membership::memberships(&ctx.doc, &ctx.blobs, ctx.author_id).await?
    {
        // Not watched is positively not followed: on a members-only channel, stopping
        // watching is leaving it.
        if !settings
            .subscriptions
            .iter()
            .any(|s| s.channel_id == channel)
        {
            continue;
        }
        let Some(author_enc_key) = pin_crypto::b64_decode(&membership.author_enc_key)
            .and_then(|k| <[u8; 32]>::try_from(k).ok())
        else {
            unsettled.insert(channel);
            continue;
        };
        follows.push(MemberFollow {
            channel,
            author: membership.author,
            author_enc_key,
        });
    }
    Ok((follows, unsettled))
}

/// The sealed form of a private follow, as kept beside it.
#[derive(serde::Serialize, serde::Deserialize)]
struct FollowSeal {
    /// The signature of the record this seals, so a seal of an older record is not taken
    /// for the current one's.
    sig: String,
    /// The record, sealed to the channel author's encryption key, base64.
    #[serde(rename = "box")]
    sealed: String,
}

/// The field a sealed follow is published under in the directory.
pub(crate) const BOXED_FIELD: &str = "box";

/// Seal a private follow to its channel's author and keep the sealed form beside it.
///
/// To the AUTHOR, not under the channel's content key: the author is the one reader a
/// follow has — they fold it and publish who follows — so nothing needs it under C, and a
/// box to a key that does not move with the epoch never has to be resealed.
async fn write_follow_seal(
    ctx: &IdentityContext,
    rkey: &str,
    follow: &MemberFollow,
    record_sig: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let sealed = pin_crypto::seal_to(&follow.author_enc_key, bytes)?;
    let seal = FollowSeal {
        sig: record_sig.to_string(),
        sealed: pin_crypto::b64_encode(&sealed),
    };
    let json = serde_json::to_vec(&seal).map_err(|e| format!("encode follow seal: {e}"))?;
    crate::write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::FOLLOW_SEAL_COLLECTION,
        rkey,
        json,
    )
    .await
}

/// What the seal kept for one follow says about publishing it.
enum SealState {
    /// No seal: the follow is published as it stands.
    Clear,
    /// Sealed, and the seal names this record.
    Sealed(String),
    /// A seal is there and will not read, or names another record. It still says the
    /// follow is private.
    Unusable,
}

async fn follow_seal_of(ctx: &IdentityContext, rkey: &str, record_sig: &str) -> SealState {
    let Ok(raw) = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::FOLLOW_SEAL_COLLECTION,
        rkey,
    )
    .await
    else {
        return SealState::Unusable;
    };
    let Some(raw) = raw else {
        return SealState::Clear;
    };
    match serde_json::from_slice::<FollowSeal>(&raw) {
        Ok(seal) if seal.sig == record_sig => SealState::Sealed(seal.sealed),
        _ => SealState::Unusable,
    }
}

/// Make sure a held private follow has a seal naming it.
async fn ensure_follow_seal(ctx: &IdentityContext, rkey: &str, follow: &MemberFollow) {
    let Ok(Some(bytes)) = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::ENDORSE_COLLECTION,
        rkey,
    )
    .await
    else {
        return;
    };
    let Ok(record) = serde_json::from_slice::<pin_engagement::Endorsement>(&bytes) else {
        return;
    };
    if matches!(
        follow_seal_of(ctx, rkey, &record.sig).await,
        SealState::Sealed(_)
    ) {
        return;
    }
    let _ = write_follow_seal(ctx, rkey, follow, &record.sig, &bytes).await;
}

/// This identity's own endorsement records, as published.
///
/// Read as opaque JSON and passed through untouched. The Curator does not need to parse an
/// endorsement to publish one, and not parsing it is what makes it unable to corrupt one —
/// the same posture it takes with the profile. Each record is independently signed, so a
/// reader verifies them one at a time and a partial or reordered read is still trustworthy.
///
/// Sorted by record key so the fingerprint below is stable: unordered iteration would make
/// every pass look like a change and re-upload the blob.
async fn own_endorsements(ctx: &IdentityContext) -> Vec<serde_json::Value> {
    let mut rkeys = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::ENDORSE_COLLECTION)
        .await
        .unwrap_or_default();
    rkeys.sort();

    let mut out = Vec::with_capacity(rkeys.len());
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
        // Skip anything unreadable rather than failing the publish: one bad record must not
        // cost an identity its whole directory.
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        let sig = value
            .get("sig")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        match follow_seal_of(ctx, &rkey, sig).await {
            SealState::Clear => out.push(value),
            SealState::Sealed(sealed) => out.push(serde_json::json!({ BOXED_FIELD: sealed })),
            // Still says this follow is private, so it is left out rather than published in
            // the clear.
            SealState::Unusable => {}
        }
    }
    out
}

/// This identity's comments, as published.
///
/// Versioned like the directory and for the same reason: a reader that guessed at the shape
/// would fail as a parse error somewhere further along.
#[derive(serde::Serialize, serde::Deserialize)]
struct CommentsDoc {
    version: u32,
    /// Signed records, verbatim and opaque — the same posture the directory takes with
    /// endorsements. Each verifies on its own, so a partial or reordered read still holds.
    comments: Vec<serde_json::Value>,
}

/// One of this identity's comments, ready to go into the blob.
///
/// The seal is worked out BEFORE the fingerprint is taken, which is what keeps that
/// fingerprint over the plaintext: a seal draws a fresh nonce every time, so fingerprinting
/// the sealed bytes would make every pass look like a change and re-upload the blob forever.
struct OwnComment {
    record: serde_json::Value,
    /// The channel whose key seals this one, when the post it is on is not public. `None`
    /// publishes the record as it stands.
    seal: Option<Seal>,
}

/// Which channel a comment is sealed under, and with what.
///
/// The channelID travels beside the key so the fingerprint can name it. Without that, a
/// channel turning from public into sealed would fingerprint identically and the blob would
/// go on serving the plaintext generation.
///
/// The epoch deliberately does NOT: a comment stays sealed under the epoch it was written
/// in. The only reader of a sealed comment is the channel's author, who derives every
/// epoch's key from their AppKey, so re-sealing on a rotation would buy nothing — and would
/// make every commenter on a channel re-upload their blob each time anyone was removed.
struct Seal {
    channel_id: String,
    key: [u8; 32],
}

/// The key of one channel this identity holds, whether it owns it or subscribes to it.
///
/// A comment can be on either — your own unlisted channel, or one somebody sent you a link
/// to — and holding K is the same fact in both cases. `None` means no key for it is held any
/// more, which is what unsubscribing leaves behind.
fn held_channel_key(settings: &SettingsView, channel_id: &str) -> Option<[u8; 32]> {
    let owned = settings
        .my_channels
        .iter()
        .find(|c| c.channel_id == channel_id)
        .map(|c| c.channel_key.as_str());
    let subscribed = || {
        settings
            .subscriptions
            .iter()
            .find(|s| s.channel_id == channel_id)
            .map(|s| s.channel_key.as_str())
    };
    owned
        .or_else(subscribed)
        .and_then(pin_crypto::channel_key_from_base64)
}

/// The author of one channel this identity holds: itself for one it owns, whoever its
/// subscription names for one it watches.
fn held_channel_author(
    app_key: &[u8; 32],
    settings: &SettingsView,
    channel_id: &str,
) -> Option<String> {
    if settings
        .my_channels
        .iter()
        .any(|c| c.channel_id == channel_id)
    {
        return Some(crate::own_did(app_key));
    }
    settings
        .subscriptions
        .iter()
        .find(|s| s.channel_id == channel_id)
        .and_then(|s| s.did_dht.clone())
}

/// What one comment's seal mark works out to.
enum SealFor {
    /// No mark: a comment on a public post, published as it stands.
    Clear,
    /// Marked, and the key is held.
    Under(Seal),
    /// Marked, and no key for that channel is held here, or its content key is not known
    /// yet because no manifest for it is cached.
    NoKey,
}

/// The channel whose key seals one comment, read from its mark.
///
/// The mark is written by the composer, which knows the subject channel's visibility; this
/// side knows how to seal and asks nothing about visibility itself. A mark naming a channel
/// no key is held for is the one case that has to stay distinguishable from no mark at all —
/// see `own_comments`.
async fn seal_for(ctx: &IdentityContext, settings: &SettingsView, rkey: &str) -> SealFor {
    let Ok(Some(raw)) = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::COMMENT_SEAL_COLLECTION,
        rkey,
    )
    .await
    else {
        return SealFor::Clear;
    };
    let Some(channel_id) = serde_json::from_slice::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| {
            v.get("channelID")
                .and_then(|c| c.as_str())
                .map(str::to_string)
        })
    else {
        // A mark that named nothing readable still SAYS this comment is not public, so it
        // still is not published. An unreadable instruction is not an absent one.
        return SealFor::NoKey;
    };
    let Some(k) = held_channel_key(settings, &channel_id) else {
        return SealFor::NoKey;
    };
    // Whose the channel is, so its cached head can be checked before its key is believed. A
    // subscription naming nobody cannot be checked, and a comment on it waits.
    let Some(author) = held_channel_author(&ctx.app_key, settings, &channel_id) else {
        return SealFor::NoKey;
    };
    // Under the channel's content key, which is what its readers open its posts with. Not
    // yet known means no manifest is cached for it, and the comment waits rather than going
    // out under a key the post's readers may not hold.
    match crate::held_content_key(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        settings,
        &channel_id,
        &k,
        &author,
    )
    .await
    {
        Some(content) => SealFor::Under(Seal {
            channel_id,
            key: content.key,
        }),
        None => SealFor::NoKey,
    }
}

/// This identity's own comment records, read out of the doc in key order, each with whatever
/// seal its mark asks for.
///
/// Sorted so the fingerprint below is stable, exactly as `own_endorsements` is: unordered
/// iteration would make every pass look like a change and re-upload the blob.
///
/// Answers with the comments to publish and how many were dropped for want of a key. A marked
/// comment whose channel key is gone is LEFT OUT rather than published in the clear — the
/// mark is the only thing that knows its post was private, so ignoring it would publish
/// exactly what it exists to withhold.
async fn own_comments(ctx: &IdentityContext, settings: &SettingsView) -> (Vec<OwnComment>, usize) {
    let mut rkeys = crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::COMMENT_COLLECTION)
        .await
        .unwrap_or_default();
    rkeys.sort();

    let mut out = Vec::with_capacity(rkeys.len());
    let mut unsealable = 0;
    for rkey in rkeys {
        let Ok(Some(raw)) = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::COMMENT_COLLECTION,
            &rkey,
        )
        .await
        else {
            continue;
        };
        let Ok(record) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        match seal_for(ctx, settings, &rkey).await {
            SealFor::Clear => out.push(OwnComment { record, seal: None }),
            SealFor::Under(seal) => out.push(OwnComment {
                record,
                seal: Some(seal),
            }),
            SealFor::NoKey => unsealable += 1,
        }
    }
    (out, unsealable)
}

/// A stable fingerprint of what a comments blob will hold.
///
/// Over the PLAINTEXT records and the channel each is sealed under, never over the sealed
/// bytes — see `OwnComment`.
fn comments_fingerprint(entries: &[OwnComment]) -> String {
    let parts: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| serde_json::json!([e.record, e.seal.as_ref().map(|s| s.channel_id.as_str())]))
        .collect();
    serde_json::Value::Array(parts).to_string()
}

/// Each comment as it goes into the blob: in the clear, or inside an opaque envelope.
fn comment_entries(entries: &[OwnComment]) -> Result<Vec<serde_json::Value>, String> {
    entries
        .iter()
        .map(|e| match &e.seal {
            None => Ok(e.record.clone()),
            Some(seal) => {
                let plain =
                    serde_json::to_vec(&e.record).map_err(|e| format!("encode comment: {e}"))?;
                let sealed = pin_crypto::encrypt(&seal.key, &plain)?;
                Ok(serde_json::json!({ crate::comments::SEALED_FIELD: sealed }))
            }
        })
        .collect()
}

/// What a pass worked out about the comments blob, to be applied once the packet naming it
/// is live.
///
/// Split from the doing for ordering. The bytes go up FIRST, so a pointer never names an
/// object that failed to land; the state record and the reclaim go LAST, after the packet,
/// so a failed publish leaves the previous generation both alive and still accounted for. A
/// state record written early would strand the object it superseded — the next pass would
/// match the new fingerprint and never learn there was an older one.
#[derive(Default)]
struct CommentsPublish {
    /// The pointer for the directory to carry.
    url: Option<String>,
    /// What to record about the blob just uploaded.
    state: Option<PublishedState>,
    /// Whether to forget the state entirely, the last comment having gone.
    clear: bool,
    /// The object nothing will point at once the packet is published.
    superseded: Option<String>,
    uploaded: bool,
}

/// What one pass needs to do about the comments blob, decided before anything is uploaded.
///
/// Separated from the doing so it can be tested without a Sia session or a doc, the same
/// reason `accept_knock` is pure over its inbox. What it decides is small and easy to get
/// backwards — whether an object is given up, and which object.
#[derive(Debug, PartialEq, Eq)]
enum CommentsPlan {
    /// No comments and none published. Nothing to point at, nothing to reclaim.
    Nothing,
    /// What is published still matches. Carry the pointer as it stands.
    Keep(String),
    /// The last comment went. Publish no pointer and give up the object.
    Drop(String),
    /// Upload these bytes under this fingerprint, superseding whatever was held.
    Upload {
        bytes: Vec<u8>,
        fp: String,
        superseded: Option<String>,
    },
}

fn plan_comments(
    held: Option<PublishedState>,
    entries: Vec<OwnComment>,
) -> Result<CommentsPlan, String> {
    if entries.is_empty() {
        // A positive answer rather than an absence: the records were read and there are
        // none, which is exactly what deleting a last comment should do.
        return Ok(match held {
            Some(h) => CommentsPlan::Drop(h.id),
            None => CommentsPlan::Nothing,
        });
    }

    // Before the seals, so an unchanged set of comments is recognised as unchanged.
    let fp = comments_fingerprint(&entries);
    // A matching fingerprint with no URL beside it cannot be pointed at, so it re-uploads.
    if let Some(h) = &held {
        if h.fp.as_deref() == Some(fp.as_str()) {
            if let Some(url) = &h.url {
                return Ok(CommentsPlan::Keep(url.clone()));
            }
        }
    }

    let doc = CommentsDoc {
        version: COMMENTS_DOC_VERSION,
        comments: comment_entries(&entries)?,
    };
    Ok(CommentsPlan::Upload {
        bytes: serde_json::to_vec(&doc).map_err(|e| format!("encode comments: {e}"))?,
        fp,
        superseded: held.map(|h| h.id),
    })
}

/// Carry out the plan as far as the bytes go, leaving the record and the reclaim to the
/// caller — see `CommentsPublish` for why those wait.
async fn publish_comments(
    ctx: &IdentityContext,
    published_key: &[u8; 32],
    entries: Vec<OwnComment>,
) -> Result<CommentsPublish, String> {
    let held = read_published(ctx, published_key, COMMENTS_RKEY).await;
    match plan_comments(held, entries)? {
        CommentsPlan::Nothing => Ok(CommentsPublish::default()),
        CommentsPlan::Keep(url) => Ok(CommentsPublish {
            url: Some(url),
            ..Default::default()
        }),
        CommentsPlan::Drop(id) => Ok(CommentsPublish {
            clear: true,
            superseded: Some(id),
            ..Default::default()
        }),
        CommentsPlan::Upload {
            bytes,
            fp,
            superseded,
        } => {
            let up = ctx.sia.upload_item(bytes, None, None).await?;
            Ok(CommentsPublish {
                url: Some(up.item_url.clone()),
                state: Some(PublishedState {
                    id: up.id,
                    url: Some(up.item_url),
                    older_id: None,
                    fp: Some(fp),
                }),
                clear: false,
                superseded,
                uploaded: true,
            })
        }
    }
}

/// A stable fingerprint of the directory's CONTENT — everything but `updatedAt`, which
/// moves on every pass and would otherwise make every pass look like a change.
fn fingerprint(doc: &DirectoryDoc) -> String {
    let mut copy = serde_json::to_value(doc).unwrap_or(serde_json::Value::Null);
    if let Some(obj) = copy.as_object_mut() {
        obj.insert("updatedAt".into(), serde_json::Value::String(String::new()));
    }
    copy.to_string()
}

/// Assemble what this identity publishes about itself, from settings and the doc.
///
/// Pulled out of the pass so it can be read over a doc without a Sia session behind it —
/// the same reason `has_anything` and `reclaim_plan` sit on their own. What goes in is the
/// interesting half: every field is CURRENT STATE, so a field this doc cannot answer for
/// is published as an absence, and an absence is what a reader treats as withdrawal.
async fn assemble_directory(
    ctx: &IdentityContext,
    settings: &SettingsView,
    comments_url: Option<String>,
    now_iso: String,
) -> DirectoryDoc {
    DirectoryDoc {
        version: DIRECTORY_DOC_VERSION,
        profile: settings.profile.clone(),
        channels: advertised_channels(settings),
        follows: settings.follows.clone(),
        handle_follows: settings.handle_follows.clone(),
        endorsements: own_endorsements(ctx).await,
        comments_url,
        followers: crate::engagement::read_person_tally(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await
            .and_then(|t| serde_json::to_value(t).ok()),
        enc_key: Some(pin_crypto::b64_encode(&pin_crypto::enc_public(
            &pin_derive::enc_key_seed(&ctx.app_key),
        ))),
        // A roster that will not read publishes no invitations this pass. Harmless: an
        // invitee who already opened theirs keeps the membership it recorded, and nothing
        // reads a box's absence as anything.
        invites: crate::members::invitation_boxes(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await
            .unwrap_or_default(),
        denials: crate::access::standing_denials(&ctx.doc, &ctx.blobs, ctx.author_id)
            .await
            .into_iter()
            .map(|d| d.sealed)
            .collect(),
        updated_at: now_iso,
    }
}

/// Whether this directory is worth publishing at all. An identity with no profile, no
/// advertised channels and no follows has nothing to say, and publishing an empty
/// document would only announce that it exists.
fn has_anything(doc: &DirectoryDoc) -> bool {
    doc.profile.is_some()
        || !doc.channels.is_empty()
        || !doc.follows.is_empty()
        || !doc.handle_follows.is_empty()
        // An identity that has only ever endorsed things still has something to publish:
        // without it, nobody could ever count what they endorsed. Same for one that has
        // only ever commented — an unpublished pointer is a comment no crawl can confirm.
        || !doc.endorsements.is_empty()
        || doc.comments_url.is_some()
        // Being followed is something to say too: it is the one count about a person.
        || doc.followers.is_some()
        // An invitation is only ever found here when its knock could not land.
        || !doc.invites.is_empty()
}

/// Which generation to reclaim, and which to keep alive, after publishing `current`.
///
/// Keep-2, exactly as a channel manifest does it, and for the same reason — which the
/// first cut of this got wrong. Publishing a new pointer does not make the old one stop
/// being served: a pkarr record takes time to propagate, and a reader resolving through
/// the public relays is handed the previous pointer for minutes afterwards. Deleting the
/// object that pointer names turns "slightly stale" into "object not found". So the
/// current AND immediately-previous generations stay alive, and only the one two
/// publishes back is reclaimed.
///
/// Pulled out of the pass so the rule is testable on its own — whether an object is given
/// up, and which object, is small and easy to get backwards.
fn reclaim_plan(held: Option<&PublishedState>, current: &str) -> (Option<String>, Option<String>) {
    match held {
        // Same object as last time — a keep-alive pass. Nothing was superseded, so no
        // generation shifts and nothing is reclaimed. Otherwise every pass would re-issue
        // the same delete forever.
        Some(h) if h.id == current => (h.older_id.clone(), None),
        // A new object supersedes the current one, which becomes the grace generation.
        // The one it displaces is two publishes back, past any propagation window.
        Some(h) => (Some(h.id.clone()), h.older_id.clone()),
        None => (None, None),
    }
}

/// One pass: assemble, upload if the content moved, and publish the packet.
///
/// The upload happens only when the content actually differs, and the publish only when the
/// records differ from what this process last published or that publish is older than
/// `REPUBLISH_AFTER_SECS` — so a pass woken by writes that change nothing published, such as
/// another device's records syncing in, costs no DHT traffic.
pub async fn publish_identity_once(
    ctx: &IdentityContext,
    now_iso: String,
    now_secs: u64,
) -> Result<IdentityOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let published_key = pin_derive::published_key(&ctx.app_key);

    let mut outcome = IdentityOutcome::default();
    // Before the directory is assembled, so a follow made since the last pass is in the blob
    // this pass publishes rather than the next one's.
    (
        outcome.follows_written,
        outcome.follows_withdrawn,
        outcome.follows_unsettled,
    ) = reconcile_follows(ctx, &settings, &now_iso).await;
    // Asked at the write, not after the pass: the follow is held whether or not the rest of
    // the pass publishes, and neither delivery nor the fold wakes on this loop's writes to
    // `endorse`. The fold counts a follow of this identity's own channel.
    if outcome.follows_written + outcome.follows_withdrawn > 0 {
        ctx.asks.deliver();
        ctx.asks.engage();
    }
    // Likewise the pins: what this identity keeps, and its own posts, said as endorsements
    // in the blob this pass publishes.
    (outcome.pins_written, outcome.pins_withdrawn) = crate::pins::reconcile_endorsements(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &now_iso,
    )
    .await;
    if outcome.pins_written + outcome.pins_withdrawn > 0 {
        ctx.asks.deliver();
        ctx.asks.engage();
    }
    // Bodies get their objects before the blob that carries them is assembled, so a comment
    // reaches a reader already pinnable rather than becoming so a pass later.
    outcome.bodies =
        crate::comments::mint_bodies(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.sia).await;
    let (entries, unsealable) = own_comments(ctx, &settings).await;
    outcome.comments_unsealable = unsealable;
    let comments = publish_comments(ctx, &published_key, entries).await?;
    outcome.comments_uploaded = comments.uploaded;

    let doc = assemble_directory(ctx, &settings, comments.url.clone(), now_iso).await;

    if !has_anything(&doc) {
        outcome.empty = true;
        return Ok(outcome);
    }

    let held = read_published(ctx, &published_key, DIRECTORY_RKEY).await;
    let fp = fingerprint(&doc);

    // Reuse the existing blob when the content hasn't moved; otherwise mint a new one.
    let did_key = pin_pkarr::public_key_from_seed(&pin_derive::did_dht_seed(&ctx.app_key))?;
    let (item_url, object_id) = match &held {
        Some(h) if h.fp.as_deref() == Some(fp.as_str()) && h.url.is_some() => {
            let url = h.url.clone().unwrap();
            // Held for `get` as the bytes at that URL, which a re-serialization is not: the
            // fingerprint ignores `updatedAt`. So a process that did not upload it reads it
            // back, once.
            if crate::serve::held_directory(&did_key, &url).is_none() {
                match ctx.sia.download_item(&url).await {
                    Ok(bytes) => crate::serve::remember_directory(&did_key, &url, bytes),
                    Err(e) => log::warn!("curator identity: directory not held for get: {e}"),
                }
            }
            (url, h.id.clone())
        }
        _ => {
            let bytes = serde_json::to_vec(&doc).map_err(|e| format!("encode directory: {e}"))?;
            let up = ctx.sia.upload_item(bytes.clone(), None, None).await?;
            outcome.uploaded = true;
            crate::serve::remember_directory(&did_key, &up.item_url, bytes);
            (up.item_url, up.id)
        }
    };

    let endpoints = live_instances(&ctx.doc, &ctx.blobs, ctx.author_id, now_secs).await;
    let endpoints: Vec<crate::InstanceAddr> = endpoints.into_iter().take(MAX_ENDPOINTS).collect();
    outcome.endpoints = endpoints.len();
    outcome.dialable = endpoints.iter().filter(|e| e.relay.is_some()).count();

    let mut records = pin_pkarr::chunk_txt(DIR_PREFIX, &item_url);
    records.push(pin_pkarr::TxtRecord {
        name: NS_PREFIX.to_string(),
        value: ctx.namespace_id.clone(),
    });
    if !endpoints.is_empty() {
        // ONE logical value rather than a record per endpoint, so the existing chunking
        // carries it and a prefix keeps a single meaning. Each entry names an endpoint
        // AND says where to reach it, so a peer dials from what it resolved here instead
        // of asking a discovery service — see the module docs on `instance`.
        records.extend(pin_pkarr::chunk_txt(
            IROH_PREFIX,
            &crate::encode_endpoints(&endpoints),
        ));
    }

    let seed = pin_derive::did_dht_seed(&ctx.app_key);
    let last = pin_pkarr::last_published(&did_key);
    if needs_publish(last.as_ref(), &records, now_secs) {
        pin_pkarr::publish(&seed, &records).await?;
    } else {
        outcome.unchanged = true;
    }
    outcome.published = true;

    let (older_id, to_reclaim) = reclaim_plan(held.as_ref(), &object_id);

    crate::write_published(
        &ctx.doc,
        ctx.author_id,
        &published_key,
        DIRECTORY_RKEY,
        &PublishedState {
            id: object_id,
            url: Some(item_url),
            older_id,
            fp: Some(fp),
        },
    )
    .await;
    // Followers are told it moved, by delivery, which knocks only where the URL is new.
    ctx.asks.deliver();

    if let Some(state) = &comments.state {
        crate::write_published(
            &ctx.doc,
            ctx.author_id,
            &published_key,
            COMMENTS_RKEY,
            state,
        )
        .await;
    }
    if comments.clear {
        let _ = crate::delete_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::PUBLISHED_COLLECTION,
            COMMENTS_RKEY,
        )
        .await;
    }

    // Reclaim the blobs nothing points at any more. The directory keeps a grace
    // generation (see `reclaim_plan`); the comments blob does not yet, so a reader served
    // a stale directory can follow its pointer to an object already given up — that
    // degrades to an empty conversation rather than to the hard failure this window used
    // to cause on the directory itself.
    crate::reclaim(
        &ctx.sia,
        [to_reclaim, comments.superseded]
            .into_iter()
            .flatten()
            .collect(),
        "identity",
    )
    .await;
    Ok(outcome)
}

/// Whether this identity is now published in a state a peer can act on, and so whether the
/// loop may settle onto its slow cadence.
///
/// Only a publish that carried at least one dialable endpoint counts. Every other outcome —
/// an error, nothing to advertise, a packet with no addresses in it — leaves this identity
/// unreachable, and being unreachable is not a state to sit in for half an hour.
///
/// Nor is a private follow waiting to be settled: a member just let in, whose channel the
/// pull loop has not cached yet, would otherwise follow it only on the next half-hour pass.
/// Whether `records` need publishing, given what this process last published — its records
/// and when it was signed — or `None` when it has published nothing (a restart, or every
/// publish so far failed, since only a successful one is remembered).
///
/// Only this process's own publishes count. Another device of this identity publishing
/// something older over this one is corrected at the next refresh rather than at once.
fn needs_publish(
    last: Option<&(Vec<pin_pkarr::TxtRecord>, u64)>,
    records: &[pin_pkarr::TxtRecord],
    now_secs: u64,
) -> bool {
    let Some((held, at)) = last else {
        return true;
    };
    let sorted = |r: &[pin_pkarr::TxtRecord]| {
        let mut v: Vec<(String, String)> = r
            .iter()
            .map(|t| (t.name.clone(), t.value.clone()))
            .collect();
        v.sort();
        v
    };
    sorted(held) != sorted(records) || now_secs.saturating_sub(*at) >= REPUBLISH_AFTER_SECS
}

fn settled(outcome: &Result<IdentityOutcome, String>) -> bool {
    matches!(outcome, Ok(o) if o.published && o.dialable > 0 && o.follows_unsettled == 0)
}

async fn read_published(
    ctx: &IdentityContext,
    key: &[u8; 32],
    rkey: &str,
) -> Option<PublishedState> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        PUBLISHED_COLLECTION,
        rkey,
    )
    .await
    .ok()
    .flatten()?;
    let blob = String::from_utf8(raw).ok()?;
    let json = pin_crypto::decrypt(key, &blob).ok()?;
    serde_json::from_slice(&json).ok()
}

/// Whether an event says something the published packet is DERIVED FROM has moved.
///
/// An ALLOWLIST, and the direction it fails in is the point: a collection nobody has
/// listed here does not wake the publisher. Being wrong that way costs one cadence of
/// staleness; being wrong the other way publishes to the DHT in a loop, because this pass
/// writes to the same doc it is watching.
///
/// Both directions of write count. A local one is this instance's own edit; a remote one is
/// another instance of the same identity syncing in a change it made while it was the one
/// that happened to be up. The packet is assembled from the doc rather than from whatever
/// this instance did, so either is news, and whichever instance publishes publishes the
/// whole truth.
///
/// TWO COLLECTIONS THE PASS READS ARE DELIBERATELY ABSENT, for the two distinct reasons
/// `snapshot`'s fingerprint cuts the same pair:
///
/// - `published` is written by this loop on EVERY pass, changed or not, because the
///   publish itself is the keep-alive. Waking on it is the loop feeding itself — the 08-29
///   snapshot churn in a shape that spends a signed DHT packet per turn rather than a Sia
///   upload.
/// - `instance` carries a liveness `at` rewritten every 15 minutes whether or not anything
///   about this identity moved, so waking on it would republish on a timer rather than on
///   news. A newly-advertised endpoint therefore waits out a cadence, which is exactly
///   what it does today; having nothing dialable AT ALL is the case the prompt retry
///   already covers.
///
/// `comment` IS here despite `mint_bodies` writing to it, because that write converges: a
/// body is minted once and the next pass writes nothing, so a new comment costs one extra
/// pass rather than a run of them.
fn directory_moved(event: &LiveEvent) -> bool {
    let (key, remote) = match event {
        LiveEvent::InsertLocal { entry } => (entry.key(), false),
        LiveEvent::InsertRemote { entry, .. } => (entry.key(), true),
        _ => return false,
    };
    let key = String::from_utf8_lossy(key);
    // Everything the directory carries that this instance writes comes with an ask: a
    // gesture, a comment or a settings write (`gesture`, `settings`); an invitation or a
    // removal, which adds a box or takes one out (`members`); a denial, which adds a box, and
    // a newer request, which retires one (`access`); becoming a member, which can make a
    // private follow (`membership`). The follows this loop signs are written by its own pass,
    // and so are the body urls it fills into comments. One that syncs in from another
    // instance of this identity is the one that wakes it: that instance may have stopped
    // before it published.
    if [
        pin_derive::ENDORSE_COLLECTION,
        pin_derive::COMMENT_COLLECTION,
        pin_derive::COMMENT_SEAL_COLLECTION,
        pin_derive::MEMBERS_COLLECTION,
        pin_derive::JOIN_DECISION_COLLECTION,
        pin_derive::JOIN_INBOX_COLLECTION,
        // Not `sub`, though a private follow also waits on its channel being cached there:
        // every watched channel's every post rewrites it, and each wake signs a DHT packet,
        // so the follow waits out a cadence instead.
        pin_derive::MEMBERSHIP_COLLECTION,
    ]
    .iter()
    .chain(pin_derive::SETTINGS_COLLECTIONS.iter())
    .any(|c| key.starts_with(&pin_derive::collection_prefix(c)))
    {
        return remote;
    }
    // Written by the engagement loop, gated on substance, so it converges.
    key.starts_with(&pin_derive::collection_prefix(
        pin_derive::PERSON_TALLY_COLLECTION,
    ))
}

/// What ended a wait.
enum Woke {
    /// A record the packet is assembled from was written.
    Written,
    /// The cadence came round.
    Timeout,
    /// The doc's stream closed and will not wake us again.
    Ended,
    /// A command asked for the directory: something it is assembled from was just made.
    Asked,
}

/// Publish, wait, repeat — forever. Clocks come from the caller, since neither
/// `SystemTime::now()` nor a date formatter is available on the wasm target.
/// Two cadences, and the loop settles onto the slow one ONLY once it has published
/// something a peer could actually dial.
///
/// Anything short of that retries promptly, and the three ways to fall short all happen on
/// an ordinary first run:
///
/// - **The pass failed.** The commonest is `settings not loaded yet`: this loop's first pass
///   fires as soon as the engine is up, which can be before the doc is marked restored.
///   Treating that like a settled success meant a fresh identity published NOTHING for half
///   an hour — no directory, no namespace, no endpoints — so nobody could resolve it, dial
///   it, or knock at it. It is the whole reason a first-run knock never landed.
/// - **Nothing to advertise yet.** Then the moment a channel is created, it should be
///   findable in seconds rather than at the next half-hour boundary.
/// - **Published, but nothing dialable.** An instance registers its address only once its
///   endpoint has reached a relay, some seconds after binding; a packet built before that
///   names endpoints without saying where they are, and a peer skips those.
///
/// The retry costs a local doc read, so an identity that stays in one of those states is
/// polling its own doc rather than the network.
///
/// A COMMAND'S ASK, OR A WRITE TO WHAT THE PACKET IS MADE OF, WAKES IT, which is what the
/// cadence alone cannot be short enough for: following somebody is a settings command, and
/// everyone waiting to read that edge — a crawler's frontier, a profile page, a follower
/// count — sits behind this loop republishing. See `directory_moved` for what counts as
/// such a write, and for the collections that must not.
///
/// `settle` delays the woken pass so it sees more of a burst that is still landing. It does
/// NOT coalesce one: the wait takes a single event and the rest stay queued, so N writes
/// are N wakes — measured, after this comment claimed otherwise. What bounds a burst is
/// the fingerprint below, which re-uploads the blob only when its content moved, and
/// `needs_publish`, which publishes the packet only when its records moved or it is due a
/// refresh. A woken pass that changes neither costs local reads and no network.
pub async fn run_identity_loop(
    ctx: IdentityContext,
    cadence: Duration,
    retry: Duration,
    settle: Duration,
    now_iso: impl Fn() -> String,
    now_secs: impl Fn() -> u64,
    on_pass: impl Fn(Result<IdentityOutcome, String>),
) -> ! {
    let asked = ctx.asks.identity_asked();
    // A doc whose stream is unavailable falls back to the cadence alone, which is slower
    // but never wrong.
    // Read without pause beside the loop, so the doc never waits on a pass; see `drain`.
    let (drain, pump, events) = crate::drain::drain("curator identity");
    match ctx.doc.subscribe().await {
        Ok(stream) => drain.add(Box::pin(stream)),
        Err(e) => {
            log::warn!("curator identity: no doc events ({e}); it wakes on its cadence alone")
        }
    }
    let mut events = Some(Box::pin(events));
    let run = async {
        loop {
            let outcome = publish_identity_once(&ctx, now_iso(), now_secs()).await;
            let reachable = settled(&outcome);
            on_pass(outcome);
            let wait = if reachable { cadence } else { retry };

            let asked_now = async {
                asked.wait().await;
                Woke::Asked
            };
            let woke = match events.as_mut() {
                Some(stream) => {
                    let woken = async {
                        loop {
                            match stream.next().await {
                                Some(Ok(ev)) if directory_moved(&ev) => return Woke::Written,
                                Some(Err(e)) => {
                                    log::warn!(
                                        "curator identity: a doc event arrived as an error: {e}"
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
                // Settled either way, so a burst of gestures is one publish.
                Woke::Written | Woke::Asked => n0_future::time::sleep(settle).await,
                Woke::Timeout => {}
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
    use crate::testnet::{synced, wrote};

    #[test]
    fn a_write_to_what_the_packet_is_made_of_wakes_the_publisher() {
        // Following somebody writes settings, and every reader of that edge waits on this
        // loop republishing. Made here, the settings command asks; synced in, it wakes.
        assert!(!directory_moved(&wrote("follow-person/did:dht:x")));
        assert!(directory_moved(&crate::testnet::synced(
            "follow-person/did:dht:x"
        )));
        // A gesture made here asks for the directory itself; one synced in from another
        // instance of this identity wakes it, since that instance may have stopped first.
        assert!(!directory_moved(&wrote("endorse/like:abc")));
        assert!(directory_moved(&crate::testnet::synced("endorse/like:abc")));
        // So does a comment and its seal mark.
        assert!(!directory_moved(&wrote("comment/abc:def")));
        assert!(directory_moved(&crate::testnet::synced("comment/abc:def")));
        assert!(!directory_moved(&wrote("comment-seal/abc:def")));
        assert!(directory_moved(&crate::testnet::synced(
            "comment-seal/abc:def"
        )));
        // Invitations, removals, answers and memberships are written by Curator code that
        // asks; synced in, they wake it.
        for own in [
            "members/chan:abc",
            "membership/chan",
            "join-decision/chan:did:dht:x",
            "join-inbox/chan:did:dht:x",
        ] {
            assert!(!directory_moved(&wrote(own)), "{own} made here");
            assert!(directory_moved(&synced(own)), "{own} synced in");
        }
        assert!(directory_moved(&wrote("person-tally/self")));

        // A neighbouring collection is not the same collection. `comment-object` is a
        // reclaim mark, written while minting a body, and prefix-matching it would wake a
        // pass for the write its own pass just made.
        assert!(!directory_moved(&wrote("comment-object/abc:def")));
        assert!(!directory_moved(&wrote("comment-log/abc:def:did:dht:x")));
        // What Activity keeps: a receipt per held record and a mark per instance. Neither
        // goes in the directory, and the mark is written whenever somebody opens the page.
        assert!(!directory_moved(&wrote(
            "receipt/engagement-log:abc:like:did:dht:x"
        )));
        assert!(!directory_moved(&wrote("seen/a1a1")));
    }

    #[test]
    fn a_synced_write_wakes_it_too() {
        // The packet is assembled from the doc rather than from what this instance did,
        // so another instance's edit is news here as much as a local one — and whichever
        // instance is up should be the one that publishes it.
        assert!(directory_moved(&synced("follow-person/did:dht:x")));
    }

    #[test]
    fn publishing_is_not_its_own_trigger() {
        // The spin this allowlist exists to prevent. A pass writes publish state EVERY
        // time, changed or not, because the publish is the keep-alive — so waking on it
        // would republish to the DHT as fast as the doc could report it.
        assert!(!directory_moved(&wrote("published/directory")));
        assert!(!directory_moved(&wrote("published/comments")));

        // A liveness heartbeat, rewritten every 15 minutes whether or not this identity
        // moved. Waking on it republishes on a timer rather than on news.
        assert!(!directory_moved(&wrote("instance/abc")));

        // And the doc carries every other loop's writes.
        assert!(!directory_moved(&wrote("tally/chan:abc")));
        assert!(!directory_moved(&wrote("directory/did:dht:x")));
        assert!(!directory_moved(&wrote("sub/chan")));

        // Swarm churn says who we're talking to, not that anything was written.
        let peer = iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap();
        assert!(!directory_moved(&LiveEvent::NeighborUp(peer)));
    }

    fn txt(name: &str, value: &str) -> pin_pkarr::TxtRecord {
        pin_pkarr::TxtRecord {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn an_unchanged_packet_is_published_again_only_once_due() {
        let records = vec![txt("_dir0", "sia://a"), txt("_ns", "ns")];
        let last = (records.clone(), 1_000);
        assert!(
            needs_publish(None, &records, 1_000),
            "nothing published yet"
        );
        assert!(!needs_publish(Some(&last), &records, 1_000));
        assert!(!needs_publish(
            Some(&last),
            &records,
            1_000 + REPUBLISH_AFTER_SECS - 1
        ));
        assert!(needs_publish(
            Some(&last),
            &records,
            1_000 + REPUBLISH_AFTER_SECS
        ));
        // Order is the packet's, not the pass's: the same records in another order are the
        // same packet.
        let reordered = vec![txt("_ns", "ns"), txt("_dir0", "sia://a")];
        assert!(!needs_publish(Some(&last), &reordered, 1_000));
    }

    #[test]
    fn a_changed_packet_is_published_at_once() {
        let last = (vec![txt("_dir0", "sia://a"), txt("_ns", "ns")], 1_000);
        let moved = vec![txt("_dir0", "sia://b"), txt("_ns", "ns")];
        assert!(needs_publish(Some(&last), &moved, 1_000));
        let instance = vec![
            txt("_dir0", "sia://a"),
            txt("_ns", "ns"),
            txt("_iroh0", "node"),
        ];
        assert!(needs_publish(Some(&last), &instance, 1_000));
    }

    #[test]
    fn the_last_publish_is_read_back_as_signed() {
        let seed = [42u8; 32];
        let key = pin_pkarr::public_key_from_seed(&seed).unwrap();
        let records = vec![txt("_dir0", "sia://a")];
        let packet = pin_pkarr::build_packet(&seed, &records).unwrap();
        pin_pkarr::remember_published(&packet);
        let last = pin_pkarr::last_published(&key).expect("held");
        assert_eq!(last.0, records);
        let signed = packet.timestamp().as_u64() / 1_000_000;
        assert_eq!(last.1, signed);
        assert!(!needs_publish(Some(&last), &records, signed));
    }

    /// A context over one testnet identity. The Sia session is never reached —
    /// `assemble_directory` only reads the doc — but the type asks for one.
    fn ctx_over(id: &crate::testnet::Identity) -> IdentityContext {
        IdentityContext {
            asks: Default::default(),
            doc: id.doc.clone(),
            blobs: id.blobs.clone(),
            author_id: id.author_id,
            sia: std::sync::Arc::new(pin_sia::Session::new()),
            app_key: id.app_key,
            namespace_id: "ns".into(),
        }
    }

    /// Record one gesture the way the frontend does: a real signed record, at the address
    /// `endorse_rkey` computes, in the collection the loop reads.
    async fn record_gesture(id: &crate::testnet::Identity, kind: &str, subject: &str) {
        let record = pin_engagement::Endorsement::sign(
            &pin_derive::did_dht_seed(&id.app_key),
            kind,
            subject,
            "",
            "2026-09-20T12:00:00.000Z",
            None,
        )
        .expect("sign");
        crate::write_record(
            &id.doc,
            id.author_id,
            pin_derive::ENDORSE_COLLECTION,
            &pin_derive::endorse_rkey(kind, subject),
            serde_json::to_vec(&record).expect("encode"),
        )
        .await
        .expect("write endorsement");
    }

    /// The follow records held, as `(rkey, record)`.
    async fn follow_records(
        id: &crate::testnet::Identity,
    ) -> Vec<(String, pin_engagement::Endorsement)> {
        let mut out = Vec::new();
        for rkey in crate::list_rkeys(&id.doc, id.author_id, pin_derive::ENDORSE_COLLECTION)
            .await
            .unwrap()
        {
            if !rkey.starts_with("follow:") {
                continue;
            }
            let raw = read_record(
                &id.doc,
                &id.blobs,
                id.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &rkey,
            )
            .await
            .unwrap()
            .unwrap();
            out.push((rkey, serde_json::from_slice(&raw).unwrap()));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    async fn reconcile(id: &crate::testnet::Identity, at: &str) -> (usize, usize) {
        let (written, withdrawn, _) = reconcile_with_unsettled(id, at).await;
        (written, withdrawn)
    }

    /// `reconcile`, with how many private follows the pass could not settle.
    async fn reconcile_with_unsettled(
        id: &crate::testnet::Identity,
        at: &str,
    ) -> (usize, usize, usize) {
        let ctx = ctx_over(id);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");
        reconcile_follows(&ctx, &settings, at).await
    }

    #[tokio::test]
    async fn every_public_follow_becomes_a_signed_record_and_nothing_else_does() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({
            "follows": [{"didDht": "did:dht:author", "channelID": "chan1", "name": "One"}],
            "handleFollows": ["did:dht:person"],
            // A watch is private, and never tells anybody anything.
            "subscriptions": [{"channelID": "watched", "channelKey": "K", "didDht": "did:dht:w"}],
        }))
        .await;

        assert_eq!(reconcile(&me, "2026-09-28T10:00:00.000Z").await, (2, 0));
        let held = follow_records(&me).await;
        assert_eq!(
            held.iter().map(|(r, _)| r.as_str()).collect::<Vec<_>>(),
            vec!["follow:chan1", "follow:did:dht:person"]
        );
        for (_, record) in &held {
            assert!(record.verify().is_ok());
            assert_eq!(record.actor, me.did);
        }
        assert_eq!(
            held[0].1.reference.as_ref().map(|r| r.did_dht.as_str()),
            Some("did:dht:author"),
            "a channel-follow says whose channel it is, which is who delivery tells"
        );

        // Converges: a second pass writes nothing, and a held record keeps when the follow
        // was made rather than being re-signed on every pass.
        assert_eq!(reconcile(&me, "2026-09-28T11:00:00.000Z").await, (0, 0));
        assert_eq!(
            follow_records(&me).await[0].1.created_at,
            "2026-09-28T10:00:00.000Z"
        );
    }

    #[tokio::test]
    async fn an_unfollow_withdraws_its_record_and_leaves_other_gestures_alone() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({ "handleFollows": ["did:dht:a", "did:dht:b"] }))
            .await;
        reconcile(&me, "2026-09-28T10:00:00.000Z").await;
        record_gesture(&me, pin_engagement::KIND_LIKE, "some-post").await;

        me.set_settings(serde_json::json!({ "handleFollows": ["did:dht:b"] }))
            .await;
        assert_eq!(reconcile(&me, "2026-09-28T11:00:00.000Z").await, (0, 1));
        assert_eq!(
            follow_records(&me)
                .await
                .iter()
                .map(|(r, _)| r.as_str())
                .collect::<Vec<_>>(),
            vec!["follow:did:dht:b"]
        );
        assert!(
            crate::read_record(
                &me.doc,
                &me.blobs,
                me.author_id,
                pin_derive::ENDORSE_COLLECTION,
                &pin_derive::endorse_rkey(pin_engagement::KIND_LIKE, "some-post"),
            )
            .await
            .unwrap()
            .is_some(),
            "a like is somebody else's record to manage"
        );
    }

    /// Make `me` a member of `author`'s channel under K, with the channel's manifest cached
    /// the way the pull loop leaves it, at `visibility`. Answers the channelID.
    async fn member_of(
        me: &crate::testnet::Identity,
        author: &crate::testnet::Identity,
        k: &[u8; 32],
        visibility: &str,
    ) -> String {
        let channel_id = pin_crypto::channel_id(k);
        let manifest = serde_json::json!({ "name": "Back room", "visibility": visibility });
        let sealing = pin_channel::author_sealing_at(&author.app_key, k, 1, true);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Manifest,
            manifest.to_string().as_bytes(),
        )
        .unwrap();
        crate::write_record(
            &me.doc,
            me.author_id,
            crate::SUB_COLLECTION,
            &channel_id,
            blob.into_bytes(),
        )
        .await
        .unwrap();
        crate::membership::join(
            &me.doc,
            me.author_id,
            &channel_id,
            &crate::membership::Membership {
                channel_key: pin_crypto::channel_key_to_base64(k),
                author: author.did.clone(),
                author_enc_key: pin_crypto::b64_encode(&pin_crypto::enc_public(
                    &pin_derive::enc_key_seed(&author.app_key),
                )),
                leaf: 0,
                seat_id: "seat".into(),
            },
        )
        .await
        .unwrap();
        channel_id
    }

    /// Settings that watch each of `channels`, authored by `author`.
    fn watching(channels: &[(&str, &[u8; 32])], author: &str) -> serde_json::Value {
        serde_json::json!({
            "subscriptions": channels
                .iter()
                .map(|(id, k)| serde_json::json!({
                    "channelID": id,
                    "channelKey": pin_crypto::channel_key_to_base64(k),
                    "didDht": author,
                }))
                .collect::<Vec<_>>(),
        })
    }

    async fn directory_endorsements(id: &crate::testnet::Identity) -> Vec<serde_json::Value> {
        let ctx = ctx_over(id);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");
        assemble_directory(&ctx, &settings, None, "now".into())
            .await
            .endorsements
    }

    #[tokio::test]
    async fn a_watched_private_channel_is_followed_and_the_follow_is_published_sealed_to_its_author(
    ) {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let k = alice.channel_key();
        let channel = member_of(&me, &alice, &k, "private").await;
        me.set_settings(watching(&[(&channel, &k)], &alice.did))
            .await;

        assert_eq!(reconcile(&me, "2026-10-05T10:00:00.000Z").await, (1, 0));
        let held = follow_records(&me).await;
        assert_eq!(held.len(), 1);
        let record = &held[0].1;
        assert!(record.verify().is_ok());
        assert_eq!(record.subject, channel);
        assert_eq!(
            record.reference.as_ref().map(|r| r.did_dht.as_str()),
            Some(alice.did.as_str()),
            "delivery knocks it to the channel's author"
        );

        // In the directory only as a box, and only the author opens it.
        let published = directory_endorsements(&me).await;
        assert_eq!(published.len(), 1);
        assert!(published[0].get("sig").is_none(), "never in the clear");
        let sealed = pin_crypto::b64_decode(published[0][BOXED_FIELD].as_str().unwrap()).unwrap();
        let opened =
            pin_crypto::open_sealed(&pin_derive::enc_key_seed(&alice.app_key), &sealed).unwrap();
        let opened: pin_engagement::Endorsement = serde_json::from_slice(&opened).unwrap();
        assert_eq!(&opened, record);
        assert!(pin_crypto::open_sealed(&pin_derive::enc_key_seed(&me.app_key), &sealed).is_err());

        // Converges, and the box is the one made at the write: sealing again on every
        // publish would move the directory's fingerprint every pass.
        assert_eq!(reconcile(&me, "2026-10-05T11:00:00.000Z").await, (0, 0));
        assert_eq!(directory_endorsements(&me).await, published);
    }

    /// A SECRET CHANNEL'S MEMBER FOLLOWS IT, as a private one's does; one not watched is not
    /// followed. Secret works like Private inside — membership visible to its members — and
    /// differs only in not being advertised (John, 2026-10-13).
    #[tokio::test]
    async fn a_watched_secret_channel_is_followed_and_an_unwatched_one_is_not() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let secret_k = alice.channel_key();
        let secret = member_of(&me, &alice, &secret_k, "secret").await;
        let unwatched_k = [42u8; 32];
        member_of(&me, &alice, &unwatched_k, "private").await;
        me.set_settings(watching(&[(&secret, &secret_k)], &alice.did))
            .await;

        assert_eq!(reconcile(&me, "2026-10-05T10:00:00.000Z").await, (1, 0));
        let held = follow_records(&me).await;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].1.subject, secret);
        assert_eq!(
            directory_endorsements(&me).await[0].get("sig"),
            None,
            "sealed to the author, as a private follow is"
        );
    }

    #[tokio::test]
    async fn unwatching_a_private_channel_withdraws_its_follow_and_its_seal() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let k = alice.channel_key();
        let channel = member_of(&me, &alice, &k, "private").await;
        me.set_settings(watching(&[(&channel, &k)], &alice.did))
            .await;
        reconcile(&me, "2026-10-05T10:00:00.000Z").await;

        me.set_settings(serde_json::json!({})).await;
        assert_eq!(reconcile(&me, "2026-10-05T11:00:00.000Z").await, (0, 1));
        assert!(follow_records(&me).await.is_empty());
        assert!(
            crate::list_rkeys(&me.doc, me.author_id, pin_derive::FOLLOW_SEAL_COLLECTION)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_members_follow_does_not_wait_on_reading_the_channel() {
        // Being seated and watching IS following, so a channel whose manifest is not cached
        // — never pulled yet, or swept — neither withdraws the follow nor holds it unsettled.
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let k = alice.channel_key();
        let channel = member_of(&me, &alice, &k, "private").await;
        me.set_settings(watching(&[(&channel, &k)], &alice.did))
            .await;
        reconcile(&me, "2026-10-05T10:00:00.000Z").await;

        crate::delete_record(&me.doc, me.author_id, crate::SUB_COLLECTION, &channel)
            .await
            .unwrap();
        assert_eq!(
            reconcile_with_unsettled(&me, "2026-10-05T11:00:00.000Z").await,
            (0, 0, 0)
        );
        assert_eq!(follow_records(&me).await.len(), 1);
    }

    #[tokio::test]
    async fn a_follow_whose_author_key_will_not_read_is_kept_rather_than_withdrawn() {
        // Withdrawing it is leaving: the author takes the seat away when the follow goes. So
        // a membership this pass cannot seal a follow for must not lose the one it has.
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let k = alice.channel_key();
        let channel = member_of(&me, &alice, &k, "private").await;
        me.set_settings(watching(&[(&channel, &k)], &alice.did))
            .await;
        reconcile(&me, "2026-10-05T10:00:00.000Z").await;

        crate::membership::join(
            &me.doc,
            me.author_id,
            &channel,
            &crate::membership::Membership {
                channel_key: pin_crypto::channel_key_to_base64(&k),
                author: alice.did.clone(),
                author_enc_key: "not a key".into(),
                leaf: 0,
                seat_id: "seat".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            reconcile_with_unsettled(&me, "2026-10-05T11:00:00.000Z").await,
            (0, 0, 1),
            "kept, and counted as waiting so the loop comes back for it soon"
        );
        assert_eq!(follow_records(&me).await.len(), 1);
    }

    #[tokio::test]
    async fn a_follow_whose_seal_names_another_record_is_not_published_at_all() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let alice = crate::testnet::Identity::new(&world, 2).await;
        let k = alice.channel_key();
        let channel = member_of(&me, &alice, &k, "private").await;
        me.set_settings(watching(&[(&channel, &k)], &alice.did))
            .await;
        reconcile(&me, "2026-10-05T10:00:00.000Z").await;

        let rkey = pin_derive::endorse_rkey(pin_engagement::KIND_FOLLOW, &channel);
        crate::write_record(
            &me.doc,
            me.author_id,
            pin_derive::FOLLOW_SEAL_COLLECTION,
            &rkey,
            serde_json::to_vec(&serde_json::json!({ "sig": "older", "box": "x" })).unwrap(),
        )
        .await
        .unwrap();
        assert!(
            directory_endorsements(&me).await.is_empty(),
            "a seal that does not match still says the follow is private"
        );

        // And the next pass seals it again.
        reconcile(&me, "2026-10-05T11:00:00.000Z").await;
        let published = directory_endorsements(&me).await;
        assert_eq!(published.len(), 1);
        assert!(published[0].get(BOXED_FIELD).is_some());
    }

    #[tokio::test]
    async fn the_directory_carries_a_denial_while_its_request_stands() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        let bob = crate::testnet::Identity::new(&world, 2).await;
        let k = me.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        me.set_settings(serde_json::json!({
            "handleFollows": ["did:dht:x"],
            "myChannels": [{
                "channelID": channel_id,
                "channelKey": pin_crypto::channel_key_to_base64(&k),
                "visibility": "private",
            }],
        }))
        .await;
        let ctx = ctx_over(&me);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");
        let request = crate::access::request_access(
            &bob.doc,
            bob.author_id,
            &bob.app_key,
            &k,
            &me.did,
            false,
            "2026-10-03T00:00:01Z",
            &Default::default(),
        )
        .await
        .unwrap();
        crate::access::take_requests(
            &me.doc,
            &me.blobs,
            me.author_id,
            &settings,
            &me.did,
            &[crate::access::request_knock(&request)],
            &Default::default(),
        )
        .await;
        crate::access::deny(
            &me.doc,
            &me.blobs,
            me.author_id,
            &me.app_key,
            &channel_id,
            &bob.did,
            &Default::default(),
        )
        .await
        .unwrap();

        let doc = assemble_directory(&ctx, &settings, None, "now".into()).await;
        let v = serde_json::to_value(&doc).unwrap();
        let boxes = v["denials"].as_array().expect("a denials field");
        assert_eq!(boxes.len(), 1);
        let opened =
            pin_channel::denial::open_denial(&bob.app_key, &bob.did, boxes[0].as_str().unwrap())
                .unwrap();
        assert_eq!(opened.channel_id, channel_id);
    }

    #[tokio::test]
    async fn the_directory_carries_the_invitations_of_standing_members() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({ "handleFollows": ["did:dht:x"] }))
            .await;
        let ctx = ctx_over(&me);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");

        let none = assemble_directory(&ctx, &settings, None, "now".into()).await;
        assert!(serde_json::to_value(&none)
            .unwrap()
            .get("invites")
            .is_none());

        crate::members::invite(
            &me.doc,
            &me.blobs,
            me.author_id,
            &me.app_key,
            &me.channel_key(),
            "did:dht:bob",
            &pin_crypto::enc_public(&[2u8; 32]),
            "2026-10-01T00:00:00Z",
            &Default::default(),
        )
        .await
        .unwrap();
        let doc = assemble_directory(&ctx, &settings, None, "now".into()).await;
        let v = serde_json::to_value(&doc).unwrap();
        let expected = crate::members::invitation_boxes(&me.doc, &me.blobs, me.author_id)
            .await
            .unwrap();
        assert_eq!(expected.len(), 1);
        assert_eq!(v["invites"], serde_json::json!(expected));
    }

    #[tokio::test]
    async fn the_directory_carries_a_key_this_identity_can_open_a_box_sealed_to() {
        // Asserted by sealing to what was published and opening with what the AppKey
        // derives, rather than by comparing to a recomputation: the claim is that the key
        // works for the identity it names.
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({ "handleFollows": ["did:dht:x"] }))
            .await;
        let ctx = ctx_over(&me);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");

        let doc = assemble_directory(&ctx, &settings, None, "now".into()).await;
        let v = serde_json::to_value(&doc).unwrap();
        let published: [u8; 32] = pin_crypto::b64_decode(v["encKey"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let sealed = pin_crypto::seal_to(&published, b"invited").unwrap();
        assert_eq!(
            pin_crypto::open_sealed(&pin_derive::enc_key_seed(&me.app_key), &sealed).unwrap(),
            b"invited"
        );
    }

    #[tokio::test]
    async fn an_encryption_key_alone_is_not_something_to_say() {
        // An identity that has published nothing stays unannounced; carrying a key does not
        // change that.
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({})).await;
        let ctx = ctx_over(&me);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");
        let doc = assemble_directory(&ctx, &settings, None, "now".into()).await;
        assert!(doc.enc_key.is_some());
        assert!(!has_anything(&doc));
    }

    #[tokio::test]
    async fn the_directory_carries_the_person_tally_when_somebody_follows() {
        let world = crate::testnet::World::new();
        let me = crate::testnet::Identity::new(&world, 1).await;
        me.set_settings(serde_json::json!({ "handleFollows": ["did:dht:x"] }))
            .await;
        let ctx = ctx_over(&me);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");

        let nobody = assemble_directory(&ctx, &settings, None, "now".into()).await;
        assert!(
            serde_json::to_value(&nobody)
                .unwrap()
                .get("followers")
                .is_none(),
            "absent, not null, while nobody follows — so older readers see the same blob"
        );

        let tally = pin_engagement::fold(
            &[
                pin_engagement::Endorsement::sign_person_follow(&[9u8; 32], &me.did, "then")
                    .unwrap(),
            ],
            None,
            "then".into(),
        )
        .unwrap();
        crate::write_record(
            &me.doc,
            me.author_id,
            pin_derive::PERSON_TALLY_COLLECTION,
            pin_derive::PERSON_TALLY_RKEY,
            serde_json::to_vec(&tally).unwrap(),
        )
        .await
        .unwrap();
        let followed = assemble_directory(&ctx, &settings, None, "now".into()).await;
        let v = serde_json::to_value(&followed).unwrap();
        assert_eq!(v["followers"]["kinds"]["follow"]["count"], 1);
    }

    async fn published_kinds(id: &crate::testnet::Identity) -> Vec<String> {
        let ctx = ctx_over(id);
        let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .expect("settings");
        let doc =
            assemble_directory(&ctx, &settings, None, "2026-09-20T12:00:00.000Z".into()).await;
        let mut kinds: Vec<String> = doc
            .endorsements
            .iter()
            .map(|e| e["kind"].as_str().unwrap_or_default().to_string())
            .collect();
        kinds.sort();
        kinds
    }

    #[tokio::test]
    async fn a_reload_withdraws_every_gesture_nothing_puts_back() {
        // On web the doc is a fresh MemStore each session and NOTHING restores it from Sia
        // — `hydrateFromSia` exists and only the diagnostics call it. What refills it is two
        // mirrors reading localStorage: settings, and pin endorsements via
        // `catchUpEndorsements`, which builds its wanted-set from `pinStore.pinned`. A like
        // has no such trace, so nothing writes it back.
        //
        // This loop then publishes `endorsements` as CURRENT STATE, and a reader takes an
        // absence for a withdrawal. So the gesture is not merely lost locally: reloading a
        // tab republishes a directory that says it was taken back. The same shape as the
        // orphan sweep and the settings wipe — state this instance cannot answer for,
        // converted into an authoritative write.
        let world = crate::testnet::World::new();
        let settings = serde_json::json!({ "profile": { "username": "alice" } });

        let session = crate::testnet::Identity::new(&world, 9).await;
        session.set_settings(settings.clone()).await;
        record_gesture(&session, "pin", "subject-one").await;
        record_gesture(&session, "like", "subject-two").await;
        assert_eq!(
            published_kinds(&session).await,
            vec!["like".to_string(), "pin".to_string()],
            "both gestures should be in the directory this session publishes"
        );

        // The reload. Same seed is the same app key, the same did and the same namespace —
        // and a brand-new empty doc, which is what `open` builds in a browser every time.
        let reloaded = crate::testnet::Identity::new(&world, 9).await;
        assert_eq!(
            reloaded.did, session.did,
            "a reload is the same identity, or this tests two people"
        );

        // Exactly what the two mirrors put back.
        reloaded.set_settings(settings).await;
        record_gesture(&reloaded, "pin", "subject-one").await;

        assert_eq!(
            published_kinds(&reloaded).await,
            vec!["pin".to_string()],
            "the like is published as withdrawn, and nobody asked for that"
        );
    }

    fn doc(profile: Option<serde_json::Value>, channels: Vec<DirectoryChannel>) -> DirectoryDoc {
        DirectoryDoc {
            version: DIRECTORY_DOC_VERSION,
            profile,
            channels,
            follows: Vec::new(),
            handle_follows: Vec::new(),
            followers: None,
            enc_key: None,
            invites: Vec::new(),
            denials: Vec::new(),
            endorsements: Vec::new(),
            comments_url: None,
            updated_at: "2026-08-06T12:00:00.000Z".into(),
        }
    }

    // Captured from the TypeScript implementation this replaces, before it was
    // changed. Round-tripping our own output would pass while disagreeing with every
    // reader in the network about what a directory document looks like.
    //
    // Still the v3 strings, compared against with only the version number substituted. That
    // is the claim worth pinning about v4: the schema gained one OPTIONAL field and nothing
    // else moved, so every other key, its order and its form are byte-identical to what the
    // frontend wrote. Editing these literals would assert far less.
    const FULL: &str = r#"{"version":3,"profile":{"$type":"dev.sia.pin.profile","username":"john","displayName":"John Williams","bio":"builds things","avatarURL":"sia://avatar#encryption_key=a","coverURL":"sia://cover#encryption_key=b","updatedAt":"2026-08-06T12:00:00.000Z"},"channels":[{"channelID":"chan-one","key":"AAAA","name":"First"},{"channelID":"chan-two","key":"BBBB","name":"Second"}],"follows":[{"didDht":"did:dht:aaa","channelID":"c1","name":"Theirs"},{"didDht":"did:dht:bbb","channelID":"c2"}],"handleFollows":["did:dht:ccc","did:dht:ddd"],"endorsements":[],"updatedAt":"2026-08-06T12:00:00.000Z"}"#;
    const EMPTY_PROFILE: &str = r#"{"version":3,"profile":null,"channels":[],"follows":[],"handleFollows":[],"endorsements":[],"updatedAt":"2026-08-06T12:00:00.000Z"}"#;

    /// The captured v3 form at the current version, for the reason above.
    fn at_current_version(captured: &str) -> String {
        captured.replace(
            r#""version":3"#,
            &format!(r#""version":{DIRECTORY_DOC_VERSION}"#),
        )
    }

    #[test]
    fn a_full_directory_serializes_exactly_as_the_frontend_did() {
        let d = DirectoryDoc {
            version: DIRECTORY_DOC_VERSION,
            profile: Some(
                serde_json::from_str(
                    r#"{"$type":"dev.sia.pin.profile","username":"john","displayName":"John Williams","bio":"builds things","avatarURL":"sia://avatar#encryption_key=a","coverURL":"sia://cover#encryption_key=b","updatedAt":"2026-08-06T12:00:00.000Z"}"#,
                )
                .unwrap(),
            ),
            channels: vec![
                DirectoryChannel {
                    channel_id: "chan-one".into(),
                    key: "AAAA".into(),
                    name: "First".into(),
                    show_on_profile: None,
                    visibility: None,
                },
                DirectoryChannel {
                    channel_id: "chan-two".into(),
                    key: "BBBB".into(),
                    name: "Second".into(),
                    show_on_profile: None,
                    visibility: None,
                },
            ],
            follows: vec![
                serde_json::from_str(r#"{"didDht":"did:dht:aaa","channelID":"c1","name":"Theirs"}"#)
                    .unwrap(),
                serde_json::from_str(r#"{"didDht":"did:dht:bbb","channelID":"c2"}"#).unwrap(),
            ],
            handle_follows: vec!["did:dht:ccc".into(), "did:dht:ddd".into()],
            endorsements: Vec::new(),
            comments_url: None,
            followers: None,
            enc_key: None,
            invites: Vec::new(),
            denials: Vec::new(),
            updated_at: "2026-08-06T12:00:00.000Z".into(),
        };
        // Compared as parsed values, not as bytes. A directory document is PARSED by
        // its readers — nothing compares one to another as a string — and the opaque
        // members round-trip through `serde_json::Value`, which sorts object keys where
        // JavaScript preserves insertion order. Order is genuinely not part of this
        // contract; field names, nesting, and present-vs-absent are, and comparing
        // values checks all three. (A channel manifest is the opposite case: those ARE
        // compared by `JSON.stringify` equality, so their key order is load-bearing.)
        let got: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        let want: serde_json::Value = serde_json::from_str(&at_current_version(FULL)).unwrap();
        assert_eq!(got, want);
    }

    #[test]
    fn an_absent_profile_is_null_not_omitted() {
        // `JSON.stringify` writes an explicit null for a null field, and a reader
        // distinguishes "no profile" from a malformed document by finding the key.
        // Exact here, because this document has no opaque members to reorder — so it
        // also pins the top-level field order against the captured original.
        assert_eq!(
            serde_json::to_string(&doc(None, Vec::new())).unwrap(),
            at_current_version(EMPTY_PROFILE)
        );
    }

    #[test]
    fn a_comments_pointer_is_absent_until_there_is_one() {
        // Absent rather than null, so a directory from an identity that has never commented
        // is byte-identical to the v3 form it grew out of — which is what the two captured
        // vectors above are then still able to check.
        let none = serde_json::to_string(&doc(None, Vec::new())).unwrap();
        assert!(!none.contains("commentsURL"));

        let mut with = doc(None, Vec::new());
        with.comments_url = Some("sia://comments#encryption_key=k".into());
        let json = serde_json::to_string(&with).unwrap();
        // Named exactly, and placed after the endorsements it sits beside. A field name is a
        // contract no compiler checks, and this codebase has shipped a URL under a name
        // nothing read.
        assert!(json.contains(
            r#""endorsements":[],"commentsURL":"sia://comments#encryption_key=k","updatedAt""#
        ));
    }

    #[test]
    fn a_comment_alone_is_worth_publishing() {
        // An identity with no profile, no channels and no follows still has to publish once
        // it has commented: an unpublished pointer is a comment no crawl can confirm, and
        // retention checking reads absence as withdrawal.
        let mut d = doc(None, Vec::new());
        assert!(!has_anything(&d));
        d.comments_url = Some("sia://comments#encryption_key=k".into());
        assert!(has_anything(&d));
    }

    fn state(id: &str, url: Option<&str>, fp: Option<&str>) -> PublishedState {
        PublishedState {
            id: id.into(),
            url: url.map(str::to_string),
            older_id: None,
            fp: fp.map(str::to_string),
        }
    }

    const SEAL_KEY: [u8; 32] = [7u8; 32];

    fn clear(body: &str) -> OwnComment {
        OwnComment {
            record: serde_json::json!({"kind": "comment", "body": body}),
            seal: None,
        }
    }

    fn under(body: &str, channel_id: &str) -> OwnComment {
        OwnComment {
            record: serde_json::json!({"kind": "comment", "body": body}),
            seal: Some(Seal {
                channel_id: channel_id.into(),
                key: SEAL_KEY,
            }),
        }
    }

    fn one_comment() -> Vec<OwnComment> {
        vec![clear("hi")]
    }

    #[test]
    fn a_last_comment_going_gives_up_the_object() {
        // The pointer has to come out of the directory before the bytes go, so the object is
        // handed back for the caller to reclaim AFTER the packet is published rather than
        // deleted here. A reader resolving in between would otherwise find the pointer alive
        // and the object gone.
        assert_eq!(
            plan_comments(
                Some(state("obj-1", Some("sia://a"), Some("fp"))),
                Vec::new()
            )
            .unwrap(),
            CommentsPlan::Drop("obj-1".into())
        );
    }

    #[test]
    fn no_comments_and_nothing_published_does_nothing() {
        assert_eq!(
            plan_comments(None, Vec::new()).unwrap(),
            CommentsPlan::Nothing
        );
    }

    #[test]
    fn an_unchanged_blob_is_pointed_at_where_it_is() {
        // The whole reason a fingerprint is stored: a pass that changed nothing costs one
        // signed packet, never a fresh Sia object.
        let fp = comments_fingerprint(&one_comment());
        assert_eq!(
            plan_comments(
                Some(state("obj-1", Some("sia://a"), Some(&fp))),
                one_comment()
            )
            .unwrap(),
            CommentsPlan::Keep("sia://a".into())
        );
    }

    #[test]
    fn a_changed_blob_supersedes_the_one_held() {
        let plan = plan_comments(
            Some(state("obj-1", Some("sia://a"), Some("stale"))),
            one_comment(),
        )
        .unwrap();
        match plan {
            CommentsPlan::Upload {
                superseded, bytes, ..
            } => {
                assert_eq!(superseded, Some("obj-1".into()));
                assert!(String::from_utf8(bytes).unwrap().contains(r#""version":1"#));
            }
            other => panic!("expected an upload, got {other:?}"),
        }
    }

    #[test]
    fn a_matching_fingerprint_with_no_url_re_uploads() {
        // State from a pass that recorded an id and never a URL. Pointing at nothing would
        // publish a directory whose comments pointer is absent while the records exist, so
        // the blob is uploaded again rather than trusted.
        let fp = comments_fingerprint(&one_comment());
        assert!(matches!(
            plan_comments(Some(state("obj-1", None, Some(&fp))), one_comment()).unwrap(),
            CommentsPlan::Upload { .. }
        ));
    }

    #[test]
    fn the_two_blobs_this_module_publishes_supersede_independently() {
        // They share the publish-state collection with the settings snapshot, and a shared
        // rkey would make two blobs reclaim each other's object.
        let keys = [
            DIRECTORY_RKEY,
            COMMENTS_RKEY,
            pin_derive::PUBLISHED_SETTINGS_RKEY,
        ];
        let unique: std::collections::HashSet<&str> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn a_comments_blob_fingerprints_on_its_records() {
        // What decides whether a pass re-uploads. Two records in one order and the other
        // must differ, or a comment could be added and the blob left alone.
        let one = vec![clear("a"), clear("b")];
        let same = vec![clear("a"), clear("b")];
        let fewer = vec![clear("a")];
        assert_eq!(comments_fingerprint(&one), comments_fingerprint(&same));
        assert_ne!(comments_fingerprint(&one), comments_fingerprint(&fewer));
    }

    #[test]
    fn a_seal_is_fingerprinted_by_the_channel_and_not_by_its_bytes() {
        // Two properties in one, and the blob only stops churning if both hold. A seal draws
        // a fresh nonce every time, so the same comments have to fingerprint the SAME or
        // every pass looks like a change and re-uploads forever. And a comment that starts
        // being sealed has to fingerprint DIFFERENTLY, or the blob would go on serving the
        // generation that still holds it in the clear.
        assert_eq!(
            comments_fingerprint(&[under("a", "chan-one")]),
            comments_fingerprint(&[under("a", "chan-one")])
        );
        assert_ne!(
            comments_fingerprint(&[clear("a")]),
            comments_fingerprint(&[under("a", "chan-one")])
        );
        assert_ne!(
            comments_fingerprint(&[under("a", "chan-one")]),
            comments_fingerprint(&[under("a", "chan-two")])
        );
    }

    #[test]
    fn a_sealed_comment_goes_into_the_blob_opaque() {
        // The words are what this is for: the blob hangs off a world-readable directory, so
        // a comment on a post that is not public must not be legible in it.
        let entries = comment_entries(&[under("between us", "chan-one")]).unwrap();
        assert_eq!(entries.len(), 1);
        let text = entries[0].to_string();
        assert!(
            !text.contains("between us"),
            "the words are in the clear: {text}"
        );
        assert!(entries[0].get("kind").is_none());

        // And it is the same record to whoever holds the key.
        let blob = entries[0][crate::comments::SEALED_FIELD].as_str().unwrap();
        let plain = pin_crypto::decrypt(&SEAL_KEY, blob).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&plain).unwrap(),
            serde_json::json!({"kind": "comment", "body": "between us"})
        );
    }

    #[test]
    fn an_unsealed_comment_goes_into_the_blob_verbatim() {
        // What a comment on a public post is published as, and it has to stay legible: a
        // public count is auditable only by somebody who can read the records behind it
        // without holding a key.
        let entries = comment_entries(&one_comment()).unwrap();
        assert_eq!(
            entries[0],
            serde_json::json!({"kind": "comment", "body": "hi"})
        );
    }

    #[test]
    fn a_channel_key_is_found_whether_it_is_owned_or_subscribed() {
        // A comment can be on your own unlisted channel or on one you were sent a link to,
        // and holding K is the same fact either way. From JSON rather than constructed, so
        // this pins the settings field names the frontend writes.
        let settings: SettingsView = serde_json::from_str(
            r#"{"myChannels":[{"channelID":"mine","channelKey":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}],
                "subscriptions":[{"channelID":"theirs","channelKey":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="}]}"#,
        )
        .unwrap();
        assert_eq!(held_channel_key(&settings, "mine"), Some([0u8; 32]));
        assert_eq!(held_channel_key(&settings, "theirs"), Some([1u8; 32]));
        // And the case that must not fall back to publishing in the clear.
        assert_eq!(held_channel_key(&settings, "unsubscribed"), None);
    }

    #[test]
    fn a_comments_blob_carries_its_version_and_its_records_verbatim() {
        let record = serde_json::json!({
            "kind": "comment",
            "actor": "did:dht:someone",
            "subject": "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a",
            "version": "bafkreiabc",
            "createdAt": "2026-08-22T12:00:00.000Z",
            "body": "worth saying",
            "sig": "AAAA",
        });
        let json = serde_json::to_string(&CommentsDoc {
            version: COMMENTS_DOC_VERSION,
            comments: vec![record.clone()],
        })
        .unwrap();
        let back: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(back["version"], COMMENTS_DOC_VERSION);
        assert_eq!(back["comments"][0], record);
    }

    #[test]
    fn an_endorsement_travels_in_the_directory_verbatim() {
        // The published record has to be byte-for-byte what its signer wrote, because a
        // reader verifies the signature over it. Re-serializing through a type of our own
        // would risk changing what is verified — so it is carried as opaque JSON, and this
        // pins that it survives the round trip.
        let record = serde_json::json!({
            "kind": "pin",
            "actor": "did:dht:someone",
            "subject": "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a",
            "version": "bafkreisomething",
            "createdAt": "2026-08-11T12:00:00.000Z",
            "sig": "Zm9vYmFy",
        });
        let mut d = doc(None, Vec::new());
        d.endorsements = vec![record.clone()];

        let wire: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(wire["endorsements"][0], record);
        // And an identity that has only ever endorsed things still publishes: without
        // this, nobody could count what they endorsed.
        assert!(has_anything(&d));
    }

    #[test]
    fn an_identity_with_nothing_to_say_is_not_published() {
        // Publishing an empty document would announce that the identity exists while
        // telling a visitor nothing — worse than not publishing.
        assert!(!has_anything(&doc(None, Vec::new())));
        assert!(has_anything(&doc(Some(serde_json::json!({})), Vec::new())));
        assert!(has_anything(&doc(
            None,
            vec![DirectoryChannel {
                channel_id: "a".into(),
                key: "k".into(),
                name: "n".into(),
                show_on_profile: None,
                visibility: None,
            }]
        )));
    }

    #[test]
    fn only_known_public_and_private_channels_are_advertised() {
        // Parsed from JSON rather than constructed, so this also pins the settings
        // field names the frontend writes — the class of mistake that has bitten this
        // codebase before, and one no compiler on either side can see.
        let settings: SettingsView = serde_json::from_str(
            r#"{"myChannels":[
                {"channelID":"pub","channelKey":"KP","name":"Public","visibility":"public"},
                {"channelID":"obs","channelKey":"KO","name":"Secret","visibility":"secret"},
                {"channelID":"old","channelKey":"KL","name":"Legacy"},
                {"channelID":"pub2","channelKey":"KP2","name":"Also public","visibility":"public"},
                {"channelID":"pri","channelKey":"KR","name":"Private","visibility":"private"}
            ]}"#,
        )
        .unwrap();

        let got = advertised_channels(&settings);
        let ids: Vec<&str> = got.iter().map(|c| c.channel_id.as_str()).collect();
        // Order follows settings, and the name comes from settings too.
        assert_eq!(ids, vec!["pub", "pub2", "pri"]);
        assert_eq!(got[0].name, "Public");
        assert_eq!(got[0].key, "KP");
        // A private channel is listed, and says so; a public one says nothing, so its entry
        // reads as every entry has.
        assert_eq!(got[2].visibility.as_deref(), Some("private"));
        assert_eq!(got[0].visibility, None);
        assert!(!serde_json::to_string(&got[0])
            .unwrap()
            .contains("visibility"));

        // The one that matters: a channel whose visibility settings doesn't record is
        // UNKNOWN, and unknown is not published. Guessing 'public' for "old" would
        // enumerate a channel that may be obscure, which is the property obscurity is.
        assert!(!ids.contains(&"old"));
    }

    #[test]
    fn keeping_a_channel_off_the_profile_is_published_and_does_not_unadvertise_it() {
        // Parsed from JSON for the reason above: this pins the field name the frontend
        // writes, which no compiler on either side can see.
        let settings: SettingsView = serde_json::from_str(
            r#"{"myChannels":[
                {"channelID":"on","channelKey":"K1","name":"On","visibility":"public"},
                {"channelID":"off","channelKey":"K2","name":"Off","visibility":"public","showOnProfile":false},
                {"channelID":"yes","channelKey":"K3","name":"Explicit","visibility":"public","showOnProfile":true}
            ]}"#,
        )
        .unwrap();

        let got = advertised_channels(&settings);
        let ids: Vec<&str> = got.iter().map(|c| c.channel_id.as_str()).collect();

        // Off the profile is NOT off the directory. The two decide different things —
        // whether a channel is findable at all, and whether its posts stand for its
        // author — and collapsing them would make one switch do both.
        assert_eq!(ids, vec!["on", "off", "yes"]);

        // Carried only when false. An absent value reads as on, so an ordinary channel
        // adds nothing to a blob the whole graph downloads to read a display name.
        assert_eq!(got[0].show_on_profile, None);
        assert_eq!(got[1].show_on_profile, Some(false));
        assert_eq!(got[2].show_on_profile, None);

        // And it survives to the wire under the name the frontend reads.
        let json = serde_json::to_string(&got).unwrap();
        assert!(json.contains(r#""showOnProfile":false"#));
        assert_eq!(json.matches("showOnProfile").count(), 1);
    }

    /// A packet as large as a real one gets: a chunked Sia share URL, a namespace id, and
    /// a full complement of endpoints each carrying a relay URL.
    fn worst_case_records(endpoints: usize) -> Vec<pin_pkarr::TxtRecord> {
        // A Sia share URL with its encryption-key fragment — the longest thing published.
        let item_url = format!(
            "sia://sia.storage/objects/{}/shared?sv=253402214400&sig={}#encryption_key={}",
            "a".repeat(64),
            "b".repeat(96),
            "c".repeat(64)
        );
        let set: Vec<crate::InstanceAddr> = (0..endpoints)
            .map(|i| crate::InstanceAddr {
                node_id: format!("{i:0>64}"),
                relay: Some("https://use1-1.relay.n0.iroh.link./".into()),
            })
            .collect();

        let mut records = pin_pkarr::chunk_txt(DIR_PREFIX, &item_url);
        records.push(pin_pkarr::TxtRecord {
            name: NS_PREFIX.to_string(),
            value: "d".repeat(64),
        });
        records.extend(pin_pkarr::chunk_txt(
            IROH_PREFIX,
            &crate::encode_endpoints(&set),
        ));
        records
    }

    #[test]
    fn a_full_packet_fits_inside_the_dht_record_limit() {
        // THE constraint on `MAX_ENDPOINTS`, measured rather than estimated. A BEP44
        // value is capped at 1000 bytes and `build_packet` refuses to sign past it, so
        // getting this wrong means an identity silently stops publishing its coordinates
        // the moment it has one device too many.
        let packet = pin_pkarr::build_packet(&[7u8; 32], &worst_case_records(MAX_ENDPOINTS))
            .expect("a full packet must still sign");
        let size = packet.encoded_packet().len();
        assert!(size <= 1000, "packet is {size} bytes");
    }

    #[test]
    fn the_endpoint_cap_is_what_keeps_it_fitting() {
        // Paired with the test above so the cap reads as a measured limit rather than a
        // number someone picked: enough more endpoints and the packet genuinely stops
        // signing, which is what `MAX_ENDPOINTS` exists to stay under.
        let over = pin_pkarr::build_packet(&[7u8; 32], &worst_case_records(MAX_ENDPOINTS + 6));
        assert!(over.is_err(), "the cap should be the binding constraint");
    }

    fn outcome(published: bool, dialable: usize, empty: bool) -> Result<IdentityOutcome, String> {
        Ok(IdentityOutcome {
            uploaded: false,
            published,
            unchanged: false,
            endpoints: if dialable > 0 { dialable } else { 1 },
            dialable,
            empty,
            comments_uploaded: false,
            bodies: Default::default(),
            comments_unsealable: 0,
            follows_written: 0,
            follows_withdrawn: 0,
            follows_unsettled: 0,
            pins_written: 0,
            pins_withdrawn: 0,
        })
    }

    #[test]
    fn a_pass_that_published_something_dialable_settles() {
        assert!(settled(&outcome(true, 1, false)));
    }

    #[test]
    fn a_private_follow_waiting_on_its_channel_retries_rather_than_settling() {
        let mut waiting = outcome(true, 1, false).unwrap();
        waiting.follows_unsettled = 1;
        assert!(!settled(&Ok(waiting)));
    }

    #[test]
    fn a_failed_pass_retries_rather_than_settling() {
        // THE one that cost a first-run knock. This loop's first pass can fire before the
        // doc is marked restored, so `settings not loaded yet` is the ordinary
        // opening state — and settling on it meant a fresh identity published nothing at
        // all for half an hour, so nobody could resolve it, dial it, or knock at it.
        assert!(!settled(&Err("settings not loaded yet".to_string())));
    }

    #[test]
    fn an_identity_with_nothing_to_advertise_yet_retries() {
        // Otherwise creating your first channel would leave you unfindable until the next
        // half-hour boundary.
        assert!(!settled(&outcome(false, 0, true)));
    }

    #[test]
    fn a_packet_with_no_dialable_endpoint_retries() {
        // Published, but every endpoint names itself without saying where it is — which a
        // peer skips, so this identity is advertised and unreachable at the same time.
        assert!(!settled(&outcome(true, 0, false)));
    }

    fn published(id: &str, older: Option<&str>) -> PublishedState {
        PublishedState {
            id: id.into(),
            url: Some(format!("sia://{id}")),
            older_id: older.map(Into::into),
            fp: None,
        }
    }

    #[test]
    fn the_previous_generation_is_kept_alive() {
        // The bug this exists for: publishing a new pointer does not stop the old one
        // being served. A reader resolving through the public relays is handed the
        // previous pointer for minutes afterwards, so deleting the object it names turns
        // "slightly stale" into "object not found" — which is what a browser hit.
        let (older, reclaim) = reclaim_plan(Some(&published("gen1", None)), "gen2");
        assert_eq!(older.as_deref(), Some("gen1"));
        assert_eq!(reclaim, None);
    }

    #[test]
    fn only_the_generation_two_back_is_reclaimed() {
        let (older, reclaim) = reclaim_plan(Some(&published("gen2", Some("gen1"))), "gen3");
        assert_eq!(older.as_deref(), Some("gen2"));
        assert_eq!(reclaim.as_deref(), Some("gen1"));
    }

    #[test]
    fn a_keep_alive_pass_supersedes_nothing() {
        // Most passes republish the SAME object to refresh its TTL. Nothing was
        // superseded, so no generation shifts and no delete is issued — otherwise every
        // pass would re-issue the same delete, and the pass after a real supersede would
        // reclaim the generation still being served.
        let (older, reclaim) = reclaim_plan(Some(&published("gen2", Some("gen1"))), "gen2");
        assert_eq!(older.as_deref(), Some("gen1"));
        assert_eq!(reclaim, None);
    }

    #[test]
    fn a_first_publish_reclaims_nothing() {
        let (older, reclaim) = reclaim_plan(None, "gen1");
        assert_eq!(older, None);
        assert_eq!(reclaim, None);
    }

    #[test]
    fn the_fingerprint_ignores_only_the_timestamp() {
        let a = doc(Some(serde_json::json!({"username": "john"})), Vec::new());
        let mut b = doc(Some(serde_json::json!({"username": "john"})), Vec::new());
        b.updated_at = "2099-01-01T00:00:00.000Z".into();
        // Same content, different pass → no re-upload.
        assert_eq!(fingerprint(&a), fingerprint(&b));

        let c = doc(Some(serde_json::json!({"username": "jane"})), Vec::new());
        assert_ne!(fingerprint(&a), fingerprint(&c));
    }
}

/// What a sealed comment goes into the blob under, against a real doc.
#[cfg(test)]
mod comment_seals {
    use super::*;
    use crate::testnet::{Identity, World};

    #[tokio::test]
    async fn a_comment_on_an_owned_channel_is_sealed_under_its_content_key() {
        // Under the key the channel's readers open its posts with, which is no longer K: a
        // seal under K would open for anybody who can find the channel, and for a channel
        // only members may read that is everybody it was meant to exclude.
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows_and_publishes(&[]).await;
        let k = john.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        let rkey = pin_derive::comment_rkey("subject", "comment-1");
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_COLLECTION,
            &rkey,
            serde_json::to_vec(&serde_json::json!({"kind": "comment", "body": "hi"})).unwrap(),
        )
        .await
        .unwrap();
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::COMMENT_SEAL_COLLECTION,
            &rkey,
            serde_json::to_vec(&serde_json::json!({"channelID": channel_id})).unwrap(),
        )
        .await
        .unwrap();

        let ctx = john.identity_ctx();
        let settings = crate::read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
            .await
            .unwrap();
        let (comments, unsealable) = own_comments(&ctx, &settings).await;
        assert_eq!((comments.len(), unsealable), (1, 0));

        let entries = comment_entries(&comments).unwrap();
        let blob = entries[0][crate::comments::SEALED_FIELD].as_str().unwrap();
        let c = pin_channel::author_sealing(&john.app_key, &k).content.key;
        assert!(pin_crypto::decrypt(&c, blob).is_ok());
        assert!(pin_crypto::decrypt(&k, blob).is_err());
    }
}
