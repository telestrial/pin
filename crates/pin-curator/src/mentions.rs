//! Posts that mention this identity, in the channels it reads.
//!
//! No record is published and nothing is knocked for one of these. A post's facets are
//! signed under its channel's author along with the rest of the manifest, so the post IS the
//! assertion, and every channel this identity reads is already cached in `sub/` — by the pull
//! loop, and live by channel sync. What is missing is only having NOTICED: Activity says
//! when something reached you, and a manifest says nothing about that. So each post that
//! names this identity is held here, with a receipt, the first time a pass sees it.
//!
//! One writer, and absence is positive: a mention is let go only when its channel's manifest
//! is in hand and the post is gone from it or no longer names anybody here. A channel that
//! stops being read leaves its mentions where they are — no manifest is then held to say
//! otherwise, and a mention that happened did happen.
//!
//! A post in a channel this identity does NOT read reaches it by knock instead: its author's
//! Curator sends a POINTER to the post, and this side goes and reads the post to see whether
//! it does name us (`take_pointers`). The same records either way, so Activity cannot tell
//! which road a mention came by.
//!
//! Cheap when nothing moved, at two grains. A fingerprint of all of `sub/`, taken from
//! entry metadata alone, skips the whole scan when nothing there has moved since the last
//! complete one — before the channels read are worked out, which costs a read per person
//! followed. Past that, a channel whose cached manifest has the content hash the last scan
//! read is not opened.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use pin_engagement::SubjectRef;
use serde::{Deserialize, Serialize};

use crate::gone::{judge, DirectorySeen, PointerSeen, Seen, Verdict, Watch};

use crate::engagement::EngagementContext;
use crate::{read_record, SettingsView, SUB_COLLECTION};

/// What one scan did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MentionsOutcome {
    /// Channels whose manifest was opened and read.
    pub scanned: usize,
    /// Channels passed over because their manifest had not moved since the last scan.
    pub skipped: usize,
    /// Mentions taken in this pass.
    pub held: usize,
    /// Mentions let go: the post is gone or no longer names anybody here.
    pub released: usize,
    /// Pointers knocked at this identity this pass.
    pub pointed: usize,
    /// Pointers whose post could not be read this pass, left to be checked again.
    pub pending: usize,
    /// Pointers settled without holding anything: the post does not name us, or its channel
    /// is gone or not one this identity can read, which leaves the pointer dormant.
    pub dismissed: usize,
    /// Pointers naming a post by somebody this identity has blocked, dropped unread.
    pub held_back: usize,
}

/// The scan mark's prefix, so a change to what a scan reads can make every channel be read
/// again rather than trusting marks it did not write.
const SCAN_EPOCH: &str = "v1";

/// The posts in one manifest that mention `own_did`, by their mention key, with what locates
/// each post.
fn mentions_in(
    manifest: &pin_manifest::ChannelManifest,
    channel_id: &str,
    author: &str,
    own_did: &str,
) -> Vec<(String, SubjectRef)> {
    manifest
        .items
        .iter()
        .filter(|item| {
            item.facets.iter().flatten().any(|f| {
                f.features
                    .iter()
                    .any(|m| m.type_ == pin_engagement::FEATURE_MENTION && m.did == own_did)
            })
        })
        .map(|item| {
            let subject = pin_crypto::engagement_subject(channel_id, &item.published_at);
            (
                pin_derive::mention_rkey(channel_id, &subject, author),
                SubjectRef {
                    did_dht: author.to_string(),
                    channel_id: channel_id.to_string(),
                    published_at: Some(item.published_at.clone()),
                    attachment: None,
                },
            )
        })
        .collect()
}

/// Bring the held mentions up to date with every channel this identity reads.
pub(crate) async fn reconcile<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    now_iso: &str,
) -> MentionsOutcome {
    let mut outcome = MentionsOutcome::default();

    let Some(sweep) = sub_fingerprint(ctx).await else {
        // Nothing cached: nothing to read, and nothing to let go.
        return outcome;
    };
    let swept = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::MENTION_SWEEP_COLLECTION,
        pin_derive::MENTION_SWEEP_RKEY,
    )
    .await
    .ok()
    .flatten();
    if swept.as_deref() == Some(sweep.as_bytes()) {
        return outcome;
    }
    // Set false by anything left undone, so the fingerprint is recorded only for a scan that
    // finished — or a channel that would not read would never be tried again.
    let mut complete = true;

    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, settings).await;
    let wanted = crate::wanted_channels(settings, &reading);

    // Listed once, and only when some channel has to be read.
    let mut held: Option<Vec<String>> = None;

    for (channel_id, key_b64, author) in wanted {
        if author == own_did {
            continue;
        }
        let Some(hash) =
            crate::record_content_hash(&ctx.doc, ctx.author_id, SUB_COLLECTION, channel_id).await
        else {
            // Nothing cached yet: nothing to read, and nothing to let go.
            continue;
        };
        let mark = format!("{SCAN_EPOCH}:{hash}");
        let scanned = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_SCAN_COLLECTION,
            channel_id,
        )
        .await
        .ok()
        .flatten();
        if scanned.as_deref() == Some(mark.as_bytes()) {
            outcome.skipped += 1;
            continue;
        }

        let Some(manifest) = open(ctx, channel_id, key_b64, author).await else {
            // Unreadable this pass, so nothing about it is known: no mark, so it is read
            // again, and nothing let go, since an unread manifest says nothing is gone.
            complete = false;
            continue;
        };
        outcome.scanned += 1;

        let found = mentions_in(&manifest, channel_id, author, own_did);
        let keys: BTreeSet<&str> = found.iter().map(|(k, _)| k.as_str()).collect();

        let receipt = crate::receipts::Receipt {
            instance: ctx.instance_id.clone(),
            at: now_iso.to_string(),
            mention: true,
        };
        let mut all_written = true;
        for (rkey, post) in &found {
            let Ok(bytes) = serde_json::to_vec(post) else {
                all_written = false;
                continue;
            };
            match crate::receipts::hold(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
                bytes,
                Some(&receipt),
            )
            .await
            {
                Ok(true) => outcome.held += 1,
                Ok(false) => {}
                Err(_) => all_written = false,
            }
        }

        if held.is_none() {
            held = Some(
                crate::list_rkeys(&ctx.doc, ctx.author_id, pin_derive::MENTION_COLLECTION)
                    .await
                    .unwrap_or_default(),
            );
        }
        for rkey in held.iter().flatten() {
            let Some((channel, _, _)) = pin_derive::parse_mention_rkey(rkey) else {
                continue;
            };
            if channel != channel_id || keys.contains(rkey.as_str()) {
                continue;
            }
            match crate::receipts::release(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
            )
            .await
            {
                Ok(()) => outcome.released += 1,
                Err(_) => all_written = false,
            }
        }

        // Only once everything this manifest called for has landed, or a failed write would be
        // skipped on every later pass for as long as the manifest stayed the same.
        if all_written {
            if crate::write_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_SCAN_COLLECTION,
                channel_id,
                mark.into_bytes(),
            )
            .await
            .is_err()
            {
                complete = false;
            }
        } else {
            complete = false;
        }
    }

    if complete {
        let _ = crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_SWEEP_COLLECTION,
            pin_derive::MENTION_SWEEP_RKEY,
            sweep.into_bytes(),
        )
        .await;
    }
    outcome
}

/// What all of `sub/` holds, as one value: every channel with its cached manifest's content
/// hash. From entry metadata, so it reads no record. `None` when nothing is cached.
async fn sub_fingerprint<N: crate::net::Network>(ctx: &EngagementContext<N>) -> Option<String> {
    let channels = crate::list_rkeys(&ctx.doc, ctx.author_id, SUB_COLLECTION)
        .await
        .ok()?;
    if channels.is_empty() {
        return None;
    }
    let mut all = format!("{SCAN_EPOCH};");
    for channel in channels {
        let hash = crate::record_content_hash(&ctx.doc, ctx.author_id, SUB_COLLECTION, &channel)
            .await
            .unwrap_or_default();
        all.push_str(&format!("{channel}={hash};"));
    }
    Some(iroh_blobs::Hash::new(all.as_bytes()).to_string())
}

/// One cached manifest, opened with whatever this identity holds. `None` for anything that
/// will not read.
async fn open<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    channel_id: &str,
    key_b64: &str,
    author: &str,
) -> Option<pin_manifest::ChannelManifest> {
    crate::open_cached_manifest(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        channel_id,
        key_b64,
        author,
    )
    .await
}

/// Whether a knock is a pointer to a post said to mention its receiver.
pub(crate) fn is_mention_knock(value: &serde_json::Value) -> bool {
    value.get("mention").is_some()
}

/// The knock that points somebody at a post of this identity's that names them — sent when
/// the post is published, and again once the mention is gone, as a hint to look again.
pub(crate) fn pointer_knock(post: &SubjectRef) -> serde_json::Value {
    serde_json::json!({ "mention": post })
}

/// What reading the post a pointer names settled.
#[derive(Debug, PartialEq, Eq)]
enum Checked {
    /// The post is there and names us.
    Names,
    /// The manifest was read now and the post is not in it, or does not name us.
    DoesNot,
    /// Gone (`crate::gone`), or never readable from here, for this reason. Kept as dormant.
    Dormant(&'static str),
    /// Not settled. Kept, with what this read adds to what earlier reads saw.
    Unknown(Watch),
}

/// What one check came to, and whether it found the author running — their directory
/// answered — which is what makes every other pointer of theirs worth reading at once.
struct Check {
    checked: Checked,
    running: bool,
}

/// A pointer kept until it settles: the post it names, and what earlier reads of its channel
/// saw that one read cannot (`crate::gone::Watch`).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    post: SubjectRef,
    #[serde(default)]
    watch: Watch,
}

/// A pointer settled without holding anything, kept rather than deleted.
#[derive(Serialize)]
struct Dormant<'a> {
    post: &'a SubjectRef,
    why: &'a str,
    at: &'a str,
}

/// How long a pointer that did not settle waits before it is read again: a crawl's cadence
/// the first time, doubled each time after, up to a day.
const FIRST_WAIT_SECS: i64 = 10 * 60;
const LONGEST_WAIT_SECS: i64 = 24 * 60 * 60;

/// When each pending pointer is next read, by its key. Memory only, because it only
/// schedules: what is pending is in the doc, and a restart reads all of it once more.
#[derive(Clone, Default)]
pub struct PointerChecks(Arc<Mutex<HashMap<String, (i64, u32)>>>);

impl PointerChecks {
    fn due(&self, rkey: &str, now: i64) -> bool {
        self.0
            .lock()
            .map_or(true, |m| m.get(rkey).is_none_or(|(at, _)| now >= *at))
    }

    fn missed(&self, rkey: &str, now: i64) {
        if let Ok(mut m) = self.0.lock() {
            let entry = m.entry(rkey.to_string()).or_insert((now, 0));
            entry.1 = entry.1.saturating_add(1);
            let wait = FIRST_WAIT_SECS
                .saturating_mul(1 << (entry.1 - 1).min(20))
                .min(LONGEST_WAIT_SECS);
            entry.0 = now + wait;
        }
    }

    fn forget(&self, rkey: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(rkey);
        }
    }
}

fn why_of(why: crate::gone::Why) -> &'static str {
    match why {
        crate::gone::Why::Deleted => "deleted",
        crate::gone::Why::Unadvertised => "unadvertised",
        crate::gone::Why::Unpublished => "unpublished",
        crate::gone::Why::ObjectMissing => "objectMissing",
    }
}

async fn read_pending<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    rkey: &str,
) -> Option<Pending> {
    read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::MENTION_PENDING_COLLECTION,
        rkey,
    )
    .await
    .ok()
    .flatten()
    .and_then(|b| serde_json::from_slice(&b).ok())
}

/// Take the pointers knocked this pass, and check them, and every pending pointer whose
/// wait is over on a crawling pass — and then every other pending pointer of an author one
/// of those checks found running, since a sign the author is about is the best moment to
/// read what they pointed at.
///
/// THIS COSTS A NETWORK READ PER POINTER, AT THE BIDDING OF WHOEVER KNOCKS, and nothing
/// bounds it. Left that way on purpose (John, 2026-10-11): a stranger's knock is the only
/// road a mention from a channel nobody here reads can take, and trust is what will bound
/// how much attention one gets — not a rule invented here first. The bounds in place are the
/// cadence and the wait: a pointer is read once on arrival, and after that on a crawling
/// pass once its wait is over, the wait doubling up to a day while it will not settle.
///
/// A pointer is never deleted for being gone. What `crate::gone` calls gone, and one whose
/// channel can never be read from here, is moved to `MENTION_DORMANT_COLLECTION`: every
/// reading of gone has false positives and the sender never knocks again. A knock naming a
/// dormant pointer brings it back.
pub(crate) async fn take_pointers<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    knocks: &[serde_json::Value],
    blocked: &BTreeSet<String>,
    crawl: bool,
    now_iso: &str,
    outcome: &mut MentionsOutcome,
) {
    let now = crate::iso_secs(now_iso).unwrap_or(0);
    let mut knocked: BTreeSet<String> = BTreeSet::new();
    for knock in knocks {
        let Some(post) = knock
            .get("mention")
            .and_then(|v| serde_json::from_value::<SubjectRef>(v.clone()).ok())
        else {
            continue;
        };
        let Some(at) = post.published_at.as_deref() else {
            continue;
        };
        if post.did_dht == own_did
            || !post.did_dht.starts_with("did:")
            || post.channel_id.is_empty()
        {
            continue;
        }
        // Dropped before anything is written or fetched, which makes a blocked person's
        // pointers cost nothing. The author named here is not yet checked — the post is what
        // would check it — so this cannot stop somebody pointing at a post under another
        // identity's name, only make one that names a blocked author free.
        if blocked.contains(&post.did_dht) {
            outcome.held_back += 1;
            continue;
        }
        let subject = pin_crypto::engagement_subject(&post.channel_id, at);
        let rkey = pin_derive::mention_rkey(&post.channel_id, &subject, &post.did_dht);
        // A pointer already waiting keeps what earlier reads of its channel saw.
        let watch = read_pending(ctx, &rkey)
            .await
            .map(|p| p.watch)
            .unwrap_or_default();
        let Ok(bytes) = serde_json::to_vec(&Pending { post, watch }) else {
            continue;
        };
        if crate::write_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_PENDING_COLLECTION,
            &rkey,
            bytes,
        )
        .await
        .is_err()
        {
            continue;
        }
        outcome.pointed += 1;
        ctx.pointer_checks.forget(&rkey);
        let dormant = read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MENTION_DORMANT_COLLECTION,
            &rkey,
        )
        .await;
        if matches!(dormant, Ok(Some(_))) {
            let _ = crate::delete_record(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_DORMANT_COLLECTION,
                &rkey,
            )
            .await;
        }
        knocked.insert(rkey);
    }
    let rkeys = if crawl || !knocked.is_empty() {
        crate::list_rkeys(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_PENDING_COLLECTION,
        )
        .await
        .unwrap_or_else(|_| knocked.iter().cloned().collect())
    } else {
        Vec::new()
    };
    let mut pending: Vec<(String, Pending)> = Vec::new();
    for rkey in rkeys {
        if let Some(p) = read_pending(ctx, &rkey).await {
            pending.push((rkey, p));
        }
    }

    let receipt = crate::receipts::Receipt {
        instance: ctx.instance_id.clone(),
        at: now_iso.to_string(),
        mention: true,
    };
    let mut running: BTreeSet<String> = BTreeSet::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    for second in [false, true] {
        for (rkey, p) in &pending {
            if done.contains(rkey) {
                continue;
            }
            let go = if second {
                running.contains(&p.post.did_dht)
            } else {
                knocked.contains(rkey) || (crawl && ctx.pointer_checks.due(rkey, now))
            };
            if !go {
                continue;
            }
            done.insert(rkey.clone());
            let found = check(ctx, settings, own_did, &p.post, &p.watch, now).await;
            if found.running {
                running.insert(p.post.did_dht.clone());
            }
            settle(ctx, rkey, p, found.checked, &receipt, now, now_iso, outcome).await;
        }
    }
}

/// Act on what checking one pending pointer came to.
#[allow(clippy::too_many_arguments)]
async fn settle<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    rkey: &str,
    pending: &Pending,
    checked: Checked,
    receipt: &crate::receipts::Receipt,
    now: i64,
    now_iso: &str,
    outcome: &mut MentionsOutcome,
) {
    let settled = match checked {
        Checked::Names => {
            let Ok(bytes) = serde_json::to_vec(&pending.post) else {
                return;
            };
            match crate::receipts::hold(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
                bytes,
                Some(receipt),
            )
            .await
            {
                Ok(wrote) => {
                    outcome.held += usize::from(wrote);
                    true
                }
                Err(_) => false,
            }
        }
        Checked::DoesNot => {
            // Seen, so whatever was held for it goes too: the hint that brought this was
            // as likely the author telling us the mention is gone.
            if crate::receipts::release(
                &ctx.doc,
                ctx.author_id,
                pin_derive::MENTION_COLLECTION,
                rkey,
            )
            .await
            .is_ok()
            {
                outcome.dismissed += 1;
                true
            } else {
                false
            }
        }
        // What is already held is kept: this says nothing about the post's words.
        Checked::Dormant(why) => {
            let record = Dormant {
                post: &pending.post,
                why,
                at: now_iso,
            };
            let wrote = match serde_json::to_vec(&record) {
                Ok(bytes) => crate::write_record(
                    &ctx.doc,
                    ctx.author_id,
                    pin_derive::MENTION_DORMANT_COLLECTION,
                    rkey,
                    bytes,
                )
                .await
                .is_ok(),
                Err(_) => false,
            };
            if wrote {
                outcome.dismissed += 1;
            }
            wrote
        }
        Checked::Unknown(watch) => {
            outcome.pending += 1;
            ctx.pointer_checks.missed(rkey, now);
            // Written only when it moved, so a pointer that keeps not answering writes
            // nothing and the snapshot has nothing to mirror.
            if watch != pending.watch {
                let moved = Pending {
                    post: pending.post.clone(),
                    watch,
                };
                if let Ok(bytes) = serde_json::to_vec(&moved) {
                    let _ = crate::write_record(
                        &ctx.doc,
                        ctx.author_id,
                        pin_derive::MENTION_PENDING_COLLECTION,
                        rkey,
                        bytes,
                    )
                    .await;
                }
            }
            false
        }
    };
    if settled {
        ctx.pointer_checks.forget(rkey);
        let _ = crate::delete_record(
            &ctx.doc,
            ctx.author_id,
            pin_derive::MENTION_PENDING_COLLECTION,
            rkey,
        )
        .await;
    }
}

/// K for the channel a pointer names from its author's directory, and what that directory
/// said: read now, else the record held for them (`crate::ladder`). Only a directory read
/// now says the channel is NOT listed, since a held one predates anything published after it.
async fn advertised_key<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    post: &SubjectRef,
) -> (DirectorySeen, Option<[u8; 32]>) {
    let fresh = match crate::discover::resolve_directory(&ctx.net, &post.did_dht).await {
        Ok(found) => crate::discover::download_directory_blob(&ctx.net, &post.did_dht, &found.url)
            .await
            .ok(),
        Err(_) => None,
    };
    if let Some(directory) = fresh {
        let key = directory
            .get("channels")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .find(|c| c.get("channelID").and_then(|v| v.as_str()) == Some(&post.channel_id))
            .and_then(|c| c.get("key").and_then(|v| v.as_str()))
            .and_then(pin_crypto::channel_key_from_base64);
        let seen = if key.is_some() {
            DirectorySeen::Lists
        } else {
            DirectorySeen::Omits
        };
        return (seen, key);
    }
    let held = crate::discover::read_directory(&ctx.doc, &ctx.blobs, ctx.author_id, &post.did_dht)
        .await
        .and_then(|held| {
            held.channels
                .into_iter()
                .find(|c| c.channel_id == post.channel_id)
        })
        .and_then(|c| pin_crypto::channel_key_from_base64(&c.key));
    (DirectorySeen::NotRead, held)
}

/// Read the post a pointer names, and say whether it mentions `own_did` — or whether its
/// channel is gone, judged against what earlier reads saw (`crate::gone`).
async fn check<N: crate::net::Network>(
    ctx: &EngagementContext<N>,
    settings: &SettingsView,
    own_did: &str,
    post: &SubjectRef,
    watch: &Watch,
    now: i64,
) -> Check {
    let Some(at) = post.published_at.as_deref() else {
        return Check {
            checked: Checked::Dormant("unreadable"),
            running: false,
        };
    };
    // K from a channel this identity reads first — a members-only channel's only route —
    // then from what its author advertises.
    let held_key = settings
        .subscriptions
        .iter()
        .find(|s| s.channel_id == post.channel_id)
        .and_then(|s| pin_crypto::channel_key_from_base64(&s.channel_key));
    let mut directory: Option<DirectorySeen> = None;
    let k = match held_key {
        Some(k) => k,
        None => {
            let (seen, key) = advertised_key(ctx, post).await;
            directory = Some(seen);
            match key {
                Some(k) => k,
                None => {
                    let read = Seen {
                        pointer: PointerSeen::Unknown,
                        directory: seen,
                        key_elsewhere: false,
                        object_missing: false,
                    };
                    return Check {
                        checked: undecided(judge(read, watch, now), watch),
                        running: seen != DirectorySeen::NotRead,
                    };
                }
            }
        }
    };
    let running_now =
        |directory: Option<DirectorySeen>| directory.is_some_and(|d| d != DirectorySeen::NotRead);
    if pin_crypto::channel_id(&k) != post.channel_id {
        return Check {
            checked: Checked::Dormant("unreadable"),
            running: running_now(directory),
        };
    }
    let Ok(locator) = pin_channel::manifest_locator_key(&k) else {
        return Check {
            checked: Checked::Dormant("unreadable"),
            running: running_now(directory),
        };
    };

    // Along the ladder: the author's instances, the DHT, then a URL held for the channel —
    // but the pointer is read alone first, since why it missed is what `crate::gone` judges,
    // and a held URL standing in would hide it.
    let read = crate::ladder::read_pointer(
        &ctx.net,
        &locator,
        &post.did_dht,
        false,
        pin_channel::manifest_url_in,
        None,
    )
    .await;
    let pointer = match &read {
        crate::ladder::Pointer::Deleted => PointerSeen::Deleted,
        crate::ladder::Pointer::Url { .. } => PointerSeen::Current,
        crate::ladder::Pointer::Nothing(crate::ladder::Missed::Absent) => PointerSeen::Absent,
        crate::ladder::Pointer::Nothing(crate::ladder::Missed::Unknown(_)) => PointerSeen::Unknown,
    };
    // An absent pointer means something only against the author's directory, read now.
    if pointer == PointerSeen::Absent && directory.is_none() {
        directory = Some(advertised_key(ctx, post).await.0);
    }
    let running = running_now(directory);
    let seen = Seen {
        pointer,
        directory: directory.unwrap_or(DirectorySeen::NotRead),
        key_elsewhere: held_key.is_some(),
        object_missing: false,
    };
    let answer = |checked| Check { checked, running };

    let mut watch = watch.clone();
    let (url, freshness) = match read {
        crate::ladder::Pointer::Url { url, .. } => (url, crate::ladder::Freshness::Fresh),
        // The author deleted the channel, and the post with it.
        crate::ladder::Pointer::Deleted => return answer(Checked::Dormant("deleted")),
        crate::ladder::Pointer::Nothing(missed) => {
            match judge(seen, &watch, now) {
                Verdict::Gone(why) => return answer(Checked::Dormant(why_of(why))),
                Verdict::Undecided(moved) => watch = moved,
                Verdict::There => {}
            }
            let held = crate::ladder::held_manifest_url(
                &ctx.doc,
                &ctx.blobs,
                ctx.author_id,
                &post.channel_id,
            )
            .await;
            match crate::ladder::fall_back(missed, held) {
                crate::ladder::Pointer::Url { url, freshness, .. } => (url, freshness),
                // An empty or unanswered pointer with nothing held is read again rather than
                // believed, since a relay that refused or could not reach the DHT answers
                // exactly the same.
                _ => return answer(Checked::Unknown(watch)),
            }
        }
    };
    let bytes = match ctx.net.download(&url).await {
        Ok(bytes) => bytes,
        // A current pointer names a current object, so that object missing counts; a held
        // URL is two commits from being reclaimed by keep-two, so it never does.
        Err(e)
            if freshness == crate::ladder::Freshness::Fresh && pin_sia::is_object_not_held(&e) =>
        {
            let missing = Seen {
                object_missing: true,
                ..seen
            };
            return answer(undecided(judge(missing, &watch, now), &watch));
        }
        Err(_) => return answer(Checked::Unknown(watch)),
    };
    if freshness == crate::ladder::Freshness::Fresh {
        watch = Watch::default();
    }
    let Ok(blob) = String::from_utf8(bytes) else {
        return answer(Checked::Dormant("unreadable"));
    };
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    // Checked against the author the pointer names: a head anybody holding K could have made
    // proves nothing about what the author wrote.
    let Ok((json, _)) = crate::open_channel_object(
        &holdings,
        &k,
        &blob,
        pin_channel::Kind::Manifest,
        &post.did_dht,
    )
    .await
    else {
        return answer(Checked::Dormant("unreadable"));
    };
    let Ok(manifest) = serde_json::from_str::<pin_manifest::ChannelManifest>(&json) else {
        return answer(Checked::Dormant("unreadable"));
    };
    let names = mentions_in(&manifest, &post.channel_id, &post.did_dht, own_did)
        .iter()
        .any(|(_, p)| p.published_at.as_deref() == Some(at));
    answer(match (names, freshness) {
        (true, _) => Checked::Names,
        (false, crate::ladder::Freshness::Fresh) => Checked::DoesNot,
        // A held manifest predates anything published after it was read, so a post missing
        // from it may simply be newer.
        (false, crate::ladder::Freshness::Held) => Checked::Unknown(watch),
    })
}

/// A verdict as what a pending pointer does with it. `There` cannot come of a read that
/// named no object, so it leaves the watch as it was.
fn undecided(verdict: Verdict, watch: &Watch) -> Checked {
    match verdict {
        Verdict::Gone(why) => Checked::Dormant(why_of(why)),
        Verdict::Undecided(moved) => Checked::Unknown(moved),
        Verdict::There => Checked::Unknown(watch.clone()),
    }
}

#[cfg(test)]
mod tests {
    use crate::testnet::{Identity, World};
    use pin_engagement::SubjectRef;

    /// Whose channel it is, and its K.
    const AUTHOR: [u8; 32] = [9u8; 32];
    const K: [u8; 32] = [5u8; 32];
    const OTHER: [u8; 32] = [6u8; 32];

    /// A manifest of posts, each `(publishedAt, the did its words name, if any)`.
    fn manifest(posts: &[(&str, Option<&str>)]) -> String {
        let items: Vec<serde_json::Value> = posts
            .iter()
            .map(|(at, named)| {
                let mut item = serde_json::json!({
                    "id": format!("obj-{at}"),
                    "itemURL": format!("sia://{at}"),
                    "type": "text",
                    "title": "",
                    "summary": "@you look",
                    "publishedAt": at,
                    "mimeType": "text/plain",
                    "byteSize": 9,
                });
                if let Some(did) = named {
                    item["facets"] = serde_json::json!([{
                        "index": { "byteStart": 0, "byteEnd": 4 },
                        "features": [{ "$type": "pin.mention", "did": did }],
                    }]);
                }
                item
            })
            .collect();
        serde_json::json!({
            "version": 1,
            "name": "theirs",
            "description": "",
            "authorPubkey": "",
            "publishedAt": "2026-10-01T00:00:00.000Z",
            "items": items,
        })
        .to_string()
    }

    async fn cache(who: &Identity, k: &[u8; 32], bytes: Vec<u8>) {
        crate::write_record(
            &who.doc,
            who.author_id,
            crate::SUB_COLLECTION,
            &pin_crypto::channel_id(k),
            bytes,
        )
        .await
        .unwrap();
    }

    async fn sealed(who: &Identity, k: &[u8; 32], json: &str) {
        let sealing = pin_channel::author_sealing(&AUTHOR, k);
        let blob = pin_channel::seal(&sealing, pin_channel::Kind::Manifest, json.as_bytes())
            .expect("seal");
        cache(who, k, blob.into_bytes()).await;
    }

    async fn pass(who: &Identity, at: &str) -> super::MentionsOutcome {
        crate::engagement_once(
            &who.engagement_ctx(),
            &who.did,
            at.to_string(),
            false,
            false,
        )
        .await
        .expect("engagement pass")
        .mentions
    }

    async fn listed(who: &Identity) -> Vec<crate::activity::ActivityItem> {
        crate::activity::activity_page(&who.doc, &who.blobs, who.author_id, &who.did, 0, 10)
            .await
            .unwrap()
            .items
    }

    /// A POST THAT NAMES YOU, IN A CHANNEL YOU READ, IS HELD ONCE AND LET GO ONLY ON SIGHT.
    ///
    /// John reads two of the same author's channels. Of the first's three posts one names
    /// him: it is held and listed, unread, with where the post is. With nothing in `sub/`
    /// moved, a pass does not even look. With one channel moved, only that one is opened. A
    /// manifest that will not open lets nothing go, since an unread manifest says nothing is
    /// gone — and once the post stops naming him, it goes.
    #[tokio::test]
    async fn a_post_naming_you_is_held_once_and_let_go_only_on_sight() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let channel = pin_crypto::channel_id(&K);
        let subscription = |k: &[u8; 32]| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "channelKey": pin_crypto::channel_key_to_base64(k),
                "didDht": author,
            })
        };
        john.set_settings(serde_json::json!({
            "subscriptions": [subscription(&K), subscription(&OTHER)],
        }))
        .await;
        let naming = "2026-10-01T00:00:01.000Z";
        sealed(
            &john,
            &K,
            &manifest(&[
                (naming, Some(&john.did)),
                ("2026-10-01T00:00:02.000Z", None),
                ("2026-10-01T00:00:03.000Z", Some("did:dht:somebodyelse")),
            ]),
        )
        .await;
        sealed(
            &john,
            &OTHER,
            &manifest(&[("2026-10-01T00:00:04.000Z", None)]),
        )
        .await;

        let first = pass(&john, "2026-10-02T00:00:00.000Z").await;
        assert_eq!((first.scanned, first.held), (2, 1));
        let items = listed(&john).await;
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            (item.kind.as_str(), item.actor.as_str(), item.unread),
            ("mention", author.as_str(), true)
        );
        assert_eq!(
            item.subject,
            pin_crypto::engagement_subject(&channel, naming)
        );
        let post = item.post.as_ref().expect("where the post is");
        assert_eq!(
            (
                post.did_dht.as_str(),
                post.channel_id.as_str(),
                post.published_at.as_deref()
            ),
            (author.as_str(), channel.as_str(), Some(naming))
        );

        let idle = pass(&john, "2026-10-02T00:00:01.000Z").await;
        assert_eq!(
            idle,
            super::MentionsOutcome::default(),
            "nothing in sub/ moved, so nothing is looked at"
        );

        cache(&john, &K, b"not a channel object".to_vec()).await;
        let unreadable = pass(&john, "2026-10-02T00:00:02.000Z").await;
        assert_eq!(
            (unreadable.skipped, unreadable.scanned, unreadable.released),
            (1, 0, 0),
            "the unmoved channel is not opened, and the unreadable one lets nothing go"
        );
        assert_eq!(listed(&john).await.len(), 1);
        let retried = pass(&john, "2026-10-02T00:00:02.500Z").await;
        assert_eq!(
            retried.skipped, 1,
            "a scan that did not finish is not taken as done, so it is looked at again"
        );

        sealed(&john, &K, &manifest(&[(naming, None)])).await;
        let edited = pass(&john, "2026-10-02T00:00:03.000Z").await;
        assert_eq!(edited.released, 1, "the post no longer names him");
        assert!(listed(&john).await.is_empty());
    }

    /// A POINTER FROM A CHANNEL YOU DO NOT READ IS CHECKED AGAINST THE POST, AND ONLY THEN HELD.
    ///
    /// The author's channels are public and advertised in their directory; john reads none of
    /// them. A pointer to a post naming him is held. One to a post that does not is dismissed.
    /// One whose channel will not resolve waits, is not read again until a crawling pass, and
    /// is held once it can be. One into a channel the author does not advertise can never be
    /// read from here, so it is dismissed. And the same pointer knocked again after the
    /// mention is gone lets it go.
    #[tokio::test]
    async fn a_pointer_is_held_only_once_the_post_is_read_and_names_you() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows(&[]).await;
        let author = crate::own_did(&AUTHOR);
        const SLOW: [u8; 32] = [7u8; 32];
        const HIDDEN: [u8; 32] = [8u8; 32];
        let advertised = |k: &[u8; 32]| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "key": pin_crypto::channel_key_to_base64(k),
                "name": "theirs",
            })
        };
        world.publish(
            &author,
            "sia://author-dir",
            serde_json::json!({
                "profile": { "$type": "dev.sia.pin.profile", "username": "author" },
                "channels": [advertised(&K), advertised(&SLOW)],
            }),
        );
        let serve = |k: &[u8; 32], url: &str, json: &str| {
            let sealing = pin_channel::author_sealing(&AUTHOR, k);
            let blob = pin_channel::seal(&sealing, pin_channel::Kind::Manifest, json.as_bytes())
                .expect("seal");
            world.put_blob(url, blob.into_bytes());
            world.put_packet(
                &pin_channel::manifest_locator_key(k).unwrap(),
                pin_channel::manifest_records(url),
            );
        };
        let naming = "2026-10-01T00:00:01.000Z";
        let other = "2026-10-01T00:00:02.000Z";
        serve(
            &K,
            "sia://m1",
            &manifest(&[(naming, Some(&john.did)), (other, None)]),
        );

        // The slow channel's pointer answers EMPTY — what a relay that could not reach the DHT
        // answers — which must read as not yet known rather than as nothing published.
        world.put_packet(
            &pin_channel::manifest_locator_key(&SLOW).unwrap(),
            Vec::new(),
        );

        let ctx = john.engagement_ctx();
        let knock = |k: &[u8; 32], at: &str| {
            let post = SubjectRef {
                did_dht: author.clone(),
                channel_id: pin_crypto::channel_id(k),
                published_at: Some(at.to_string()),
                attachment: None,
            };
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&super::pointer_knock(&post))));
        };
        let pass = |at: &'static str, crawl: bool| {
            let ctx = &ctx;
            let did = john.did.clone();
            // A knock is taken as it lands; a pointer left waiting is read again by a crawl.
            async move {
                if crawl {
                    crate::engagement_once(ctx, &did, at.to_string(), true, false).await
                } else {
                    crate::take_knocks(ctx, &did, at.to_string()).await
                }
                .expect("engagement pass")
                .mentions
            }
        };
        let pending = || async {
            crate::list_rkeys(
                &john.doc,
                john.author_id,
                pin_derive::MENTION_PENDING_COLLECTION,
            )
            .await
            .unwrap()
            .len()
        };

        knock(&K, naming);
        knock(&K, other);
        knock(&SLOW, naming);
        knock(&HIDDEN, naming);
        let first = pass("2026-10-02T00:00:00.000Z", false).await;
        assert_eq!(
            (first.pointed, first.held, first.dismissed, first.pending),
            (4, 1, 2, 1),
            "held the one naming him; dismissed the one that does not and the unadvertised \
             channel; the one that will not resolve waits",
        );
        let items = listed(&john).await;
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].kind.as_str(), items[0].actor.as_str()),
            ("mention", author.as_str())
        );
        assert_eq!(pending().await, 1);

        let quiet = pass("2026-10-02T00:00:01.000Z", false).await;
        assert_eq!(
            (quiet.pointed, quiet.pending, quiet.held),
            (0, 0, 0),
            "a waiting pointer is not read again on an ordinary pass"
        );

        serve(&SLOW, "sia://slow", &manifest(&[(naming, Some(&john.did))]));
        let early = pass("2026-10-02T00:00:02.000Z", true).await;
        assert_eq!(
            (early.held, early.pending),
            (0, 0),
            "a crawl before its wait is over leaves it alone"
        );
        let crawled = pass("2026-10-02T00:11:00.000Z", true).await;
        assert_eq!(
            crawled.held, 1,
            "a crawling pass once the wait is over reads it again, and now it can"
        );
        assert_eq!(pending().await, 0);
        assert_eq!(listed(&john).await.len(), 2);

        serve(&K, "sia://m2", &manifest(&[(naming, None), (other, None)]));
        knock(&K, naming);
        let recalled = pass("2026-10-02T00:11:01.000Z", false).await;
        assert_eq!(recalled.dismissed, 1, "the post no longer names him");
        assert_eq!(listed(&john).await.len(), 1);
    }

    /// A POINTER INTO A CHANNEL WHOSE AUTHOR HAS GONE QUIET IS READ FROM WHAT IS HELD, and a
    /// held read only ever holds. The author's packet and the channel's pointer have both
    /// aged off; john holds their directory and the manifest's URL from earlier reads. A post
    /// naming him is held. One the held manifest does not carry, and one into a channel the
    /// held directory does not advertise, wait rather than being dismissed, since either may
    /// be newer than the read.
    #[tokio::test]
    async fn a_pointer_into_a_quiet_channel_is_read_from_what_is_held() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        john.follows(&[]).await;
        let author = crate::own_did(&AUTHOR);
        let channel = pin_crypto::channel_id(&K);
        world.publish(
            &author,
            "sia://author-dir",
            serde_json::json!({
                "channels": [{
                    "channelID": channel,
                    "key": pin_crypto::channel_key_to_base64(&K),
                    "name": "theirs",
                }],
            }),
        );
        john.hop_one(&author).await;
        let naming = "2026-10-01T00:00:01.000Z";
        let sealing = pin_channel::author_sealing(&AUTHOR, &K);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Manifest,
            manifest(&[(naming, Some(&john.did))]).as_bytes(),
        )
        .expect("seal");
        world.put_blob("sia://m1", blob.into_bytes());
        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::PULL_COLLECTION,
            &channel,
            serde_json::to_vec(&serde_json::json!({"url": "sia://m1"})).unwrap(),
        )
        .await
        .unwrap();
        world.put_packet(&author, Vec::new());
        world.put_packet(&pin_channel::manifest_locator_key(&K).unwrap(), Vec::new());

        let ctx = john.engagement_ctx();
        let knock = |channel_id: &str, at: &str| {
            let post = SubjectRef {
                did_dht: author.clone(),
                channel_id: channel_id.to_string(),
                published_at: Some(at.to_string()),
                attachment: None,
            };
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&super::pointer_knock(&post))));
        };
        knock(&channel, naming);
        knock(&channel, "2026-10-01T00:00:09.000Z");
        knock(&pin_crypto::channel_id(&OTHER), naming);
        let taken = crate::take_knocks(&ctx, &john.did, "2026-10-02T00:00:00.000Z".into())
            .await
            .expect("knocks")
            .mentions;
        assert_eq!(
            (taken.pointed, taken.held, taken.dismissed, taken.pending),
            (3, 1, 0, 2),
            "held the one the held manifest names; the post it does not carry and the channel              the held directory does not advertise both wait",
        );
    }

    /// A POINTER GOES DORMANT ONLY WHEN ITS CHANNEL IS GONE (`crate::gone`), and a knock
    /// brings it back. Four channels, the author running throughout (their directory answers):
    /// one marked deleted goes at once; one the directory lists whose pointer is lost waits
    /// however long; one the directory never lists, held by its key, goes once its pointer has
    /// been absent a keep-alive apart; one whose current pointer names a missing object goes
    /// once it has been missing an hour.
    #[tokio::test]
    async fn a_pointer_goes_dormant_only_when_its_channel_is_gone() {
        const LISTED: [u8; 32] = [11u8; 32];
        const SECRET: [u8; 32] = [12u8; 32];
        const DELETED: [u8; 32] = [13u8; 32];
        const MISSING: [u8; 32] = [14u8; 32];
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        john.set_settings(serde_json::json!({
            "handleFollows": [],
            "subscriptions": [{
                "channelID": pin_crypto::channel_id(&SECRET),
                "channelKey": pin_crypto::channel_key_to_base64(&SECRET),
                "didDht": author,
            }],
        }))
        .await;
        let advertised = |k: &[u8; 32]| {
            serde_json::json!({
                "channelID": pin_crypto::channel_id(k),
                "key": pin_crypto::channel_key_to_base64(k),
                "name": "theirs",
            })
        };
        world.publish(
            &author,
            "sia://author-dir",
            serde_json::json!({
                "channels": [advertised(&LISTED), advertised(&DELETED), advertised(&MISSING)],
            }),
        );
        let locator = |k: &[u8; 32]| pin_channel::manifest_locator_key(k).unwrap();
        world.put_packet(&locator(&LISTED), Vec::new());
        world.put_packet(&locator(&SECRET), Vec::new());
        world.put_packet(
            &locator(&DELETED),
            pin_channel::manifest_records(pin_channel::DELETED_POINTER),
        );
        world.put_packet(
            &locator(&MISSING),
            pin_channel::manifest_records("sia://gone"),
        );

        let naming = "2026-10-01T00:00:01.000Z";
        let ctx = john.engagement_ctx();
        let knock = |k: &[u8; 32]| {
            let post = SubjectRef {
                did_dht: author.clone(),
                channel_id: pin_crypto::channel_id(k),
                published_at: Some(naming.to_string()),
                attachment: None,
            };
            assert!(pin_rpc::HeyHandler::new(ctx.inbox.clone())
                .accept_knock(&pin_rpc::hey_request(&super::pointer_knock(&post))));
        };
        let rkey = |k: &[u8; 32]| {
            let channel = pin_crypto::channel_id(k);
            pin_derive::mention_rkey(
                &channel,
                &pin_crypto::engagement_subject(&channel, naming),
                &author,
            )
        };
        let held = |collection: &'static str| {
            let john = &john;
            async move {
                let mut keys = crate::list_rkeys(&john.doc, john.author_id, collection)
                    .await
                    .unwrap();
                keys.sort();
                keys
            }
        };
        let sorted = |ks: &[&[u8; 32]]| {
            let mut keys: Vec<String> = ks.iter().map(|k| rkey(k)).collect();
            keys.sort();
            keys
        };
        let crawl = |at: &'static str| {
            let ctx = &ctx;
            let did = john.did.clone();
            async move {
                crate::engagement_once(ctx, &did, at.to_string(), true, false)
                    .await
                    .expect("crawl")
                    .mentions
            }
        };

        for k in [&LISTED, &SECRET, &DELETED, &MISSING] {
            knock(k);
        }
        let first = crate::take_knocks(&ctx, &john.did, "2026-10-02T00:00:00.000Z".into())
            .await
            .expect("knocks")
            .mentions;
        assert_eq!(
            (first.pointed, first.dismissed, first.pending),
            (4, 1, 3),
            "the deleted channel goes at once; the rest wait"
        );

        let soon = crawl("2026-10-02T00:11:00.000Z").await;
        assert_eq!(
            (soon.dismissed, soon.pending),
            (0, 3),
            "nothing has lasted long enough"
        );

        let keep_alive = crawl("2026-10-02T00:31:00.000Z").await;
        assert_eq!(
            (keep_alive.dismissed, keep_alive.pending),
            (1, 2),
            "the unlisted channel's pointer, absent a keep-alive apart, goes"
        );

        let hour = crawl("2026-10-02T01:11:00.000Z").await;
        assert_eq!(
            (hour.dismissed, hour.pending),
            (1, 1),
            "the object missing an hour goes; the listed channel's lost pointer still waits"
        );
        assert_eq!(
            held(pin_derive::MENTION_PENDING_COLLECTION).await,
            sorted(&[&LISTED])
        );
        assert_eq!(
            held(pin_derive::MENTION_DORMANT_COLLECTION).await,
            sorted(&[&SECRET, &DELETED, &MISSING]),
            "kept, never deleted"
        );

        knock(&SECRET);
        let back = crate::take_knocks(&ctx, &john.did, "2026-10-02T01:12:00.000Z".into())
            .await
            .expect("knocks")
            .mentions;
        assert_eq!(
            (back.pointed, back.pending),
            (1, 2),
            "and finding the author running, reads their other pointer before its wait is over"
        );
        assert_eq!(
            held(pin_derive::MENTION_DORMANT_COLLECTION).await,
            sorted(&[&DELETED, &MISSING]),
            "a knock brings a dormant pointer back"
        );
        assert!(held(pin_derive::MENTION_PENDING_COLLECTION)
            .await
            .contains(&rkey(&SECRET)));
    }
}
