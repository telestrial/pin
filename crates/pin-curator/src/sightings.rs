//! What this identity has read of other people's channels, and whose profiles it landed on.
//!
//! A channel's sighting is written by ANY read of it: a page landing on it, and the
//! resolution queue reading down a person's server. The record collects EVERY reference the
//! channel makes (its author, the authors it reposts, the people its posts and comments
//! mention, everybody who commented), because a reference written down is a person this
//! Curator can go and read later and one dropped is a person it cannot. Every one of them
//! goes on the resolution queue.
//!
//! The VIEW fields — the day it was last looked at, on how many days — move only when a
//! screen opened it. That split is what keeps attention apart from everything else: what a
//! channel names is collected by anyone's read, and only the view fields say you looked.
//!
//! Private to this identity: nothing here is published, counted, knocked or followed.
//! Attention is not endorsement.
//!
//! Written only when what it says moves. When it was looked at is kept to the DAY, and how
//! often as a count of days, so a second visit on the same day writes nothing and moves no
//! snapshot.

use std::collections::{BTreeMap, BTreeSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};
use pin_engagement::Conversation;
use pin_manifest::{ChannelManifest, ChannelVisibility};
use serde::{Deserialize, Serialize};

use crate::discover::DiscoverContext;
use crate::ladder::{Freshness, Missed, Pointer};

/// How a sighting names somebody.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// Whose channel it is.
    Author,
    /// The author of a post the channel reposts.
    Reposted,
    /// Somebody a post or a comment mentions.
    Mentioned,
    /// Somebody who commented or replied on one of its posts.
    Commented,
}

/// One person a sighting names, and every way it names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub did: String,
    pub how: BTreeSet<How>,
}

/// A channel this identity has read, by a visit or by the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSighting {
    /// K, base64 — what lets this Curator read the channel again.
    #[serde(rename = "channelKey")]
    pub channel_key: String,
    pub name: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<ChannelVisibility>,
    /// Whether its posts take comments. `None` when only its profile could be read, which a
    /// reader treats as off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<bool>,
    /// Sorted by did.
    #[serde(default)]
    pub people: Vec<Named>,
    /// The day a screen last opened it, `YYYY-MM-DD`. `None` when only the queue has read
    /// it.
    #[serde(rename = "lookedOn", default, skip_serializing_if = "Option::is_none")]
    pub looked_on: Option<String>,
    /// On how many days a screen has opened it.
    #[serde(rename = "daysVisited", default, skip_serializing_if = "is_zero")]
    pub days_visited: u32,
    /// The manifest object this was read from. Sia is content-addressed, so a pointer still
    /// naming it proves the manifest unchanged.
    #[serde(
        rename = "manifestURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub manifest_url: Option<String>,
    /// The conversations object the commenters were read from; `None` when it publishes
    /// none or they have never been read.
    #[serde(
        rename = "conversationsURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversations_url: Option<String>,
    /// The tallies object the counts were last read from, for when the pointer names none.
    #[serde(
        rename = "talliesURL",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tallies_url: Option<String>,
    /// What earlier visits saw that one cannot, while a read is in question (`crate::gone`).
    #[serde(default, skip_serializing_if = "crate::gone::Watch::is_clear")]
    pub watch: crate::gone::Watch,
    /// Set once a visit judges it gone; cleared by the next read that opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<SightingGone>,
}

/// A sighted channel judged gone, and when. The sighting stays: gone is dormant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightingGone {
    pub why: crate::gone::Why,
    /// When it was first judged gone (Unix seconds).
    pub since: i64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A person whose profile this identity landed on. What they publish is in the crawl's
/// `directory/` record; this says only that they were looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonSighting {
    #[serde(rename = "lookedOn")]
    pub looked_on: String,
    #[serde(rename = "daysVisited")]
    pub days_visited: u32,
}

/// What opening a channel found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChannelVisit {
    /// Its manifest, as the channel's page renders it, with the counts and conversations its
    /// posts show, by subject. A page holds these for as long as it is open; nothing here is
    /// cached for a channel this identity neither reads nor owns. Either is `None` when it
    /// would not read, which says nothing about what was published; empty when the channel
    /// publishes none.
    ///
    /// `freshness` says whether the pointer named the manifest now, or whether it named
    /// nothing (or nobody answered) and this is the manifest this identity read last — what
    /// an author offline past the pointer's expiry leaves readable.
    Read {
        manifest: serde_json::Value,
        tallies: Option<BTreeMap<String, serde_json::Value>>,
        conversations: Option<BTreeMap<String, Conversation>>,
        freshness: Freshness,
    },
    /// Only members may read its posts, and this identity is not one: its profile, which is
    /// what its page shows, and how current it is, as for `Read`.
    MembersOnly {
        profile: serde_json::Value,
        /// How many follow it, from the head of its tallies — the one thing about who
        /// follows a private channel a non-member may know. `None` when no tallies are
        /// published, when they carry no such count, or when they would not read.
        followers: Option<u64>,
        freshness: Freshness,
    },
    /// Only members may see it at all, and this identity is not one.
    NotInvited,
    /// This identity holds a membership and has not yet climbed to the key it opens with.
    Opening,
    /// Somebody answered, nothing is published at its locator, and this identity holds no
    /// earlier read of it.
    Absent,
    /// Judged gone by `crate::gone`, for this reason.
    Gone { why: crate::gone::Why },
    /// Nobody answered, or what was published would not open. Says nothing about it.
    Unreachable { reason: String },
}

/// A page landing on a channel: read it now, record the sighting, and answer with what was
/// found.
///
/// Read directly rather than by a pass, because the page waits on it. The author's own
/// instances are asked first; as this identity when it reads the channel as a member or as
/// its author, under the unpublished key otherwise. This identity's own channels are read
/// and not recorded, since it holds them already.
pub async fn visit_channel<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    channel_key: &[u8; 32],
    author: &str,
    now_iso: &str,
) -> ChannelVisit {
    read(ctx, own_did, channel_key, author, now_iso, true).await
}

/// A channel read now as a page visit reads it, recording what it names and counting no
/// view: for work the person asked for that needs what a channel says — a pin of something
/// in it — rather than a page that shows it.
pub async fn read_channel_now<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    channel_key: &[u8; 32],
    author: &str,
    now_iso: &str,
) -> ChannelVisit {
    read(ctx, own_did, channel_key, author, now_iso, false).await
}

/// `visit_channel`, counting a view or not.
async fn read<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    channel_key: &[u8; 32],
    author: &str,
    now_iso: &str,
    view: bool,
) -> ChannelVisit {
    let channel_id = pin_crypto::channel_id(channel_key);
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    let member = matches!(
        crate::read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MEMBERSHIP_COLLECTION,
            &channel_id,
        )
        .await,
        Ok(Some(_))
    );
    let own = author == own_did;
    let named = member || own;
    let reading = Reading {
        net: &ctx.net,
        holdings: &holdings,
        channel_key,
        author,
        named,
        held_conversations: crate::ladder::held_conversations_url(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &channel_id,
        )
        .await,
        held_tallies: crate::ladder::held_tallies_url(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &channel_id,
        )
        .await,
    };

    let key = match pin_channel::manifest_locator_key(channel_key) {
        Ok(key) => key,
        Err(reason) => return ChannelVisit::Unreachable { reason },
    };
    let now = crate::iso_secs(now_iso).unwrap_or(0);
    let sighting_rkey = pin_derive::sighting_channel_rkey(&channel_id);
    let sighting: Option<ChannelSighting> =
        read_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, &sighting_rkey).await;
    // A read that opened nothing, judged and recorded on the sighting (`visit_miss`).
    let miss = |pointer, directory, object_missing| {
        let (verdict, moved) =
            visit_miss(sighting.as_ref(), pointer, directory, object_missing, now);
        let rkey = &sighting_rkey;
        async move {
            if let Some(moved) = moved {
                write_sighting(&ctx.doc, ctx.author_id, rkey, &moved).await;
            }
            if matches!(verdict, crate::gone::Verdict::Gone(_)) {
                crate::held::release_channel(&ctx.doc, &ctx.blobs, ctx.author_id, channel_key)
                    .await;
            }
            verdict
        }
    };

    // The pointer alone first, since why it missed is what `crate::gone` judges, and a held
    // URL standing in would hide it; then the URL read last.
    let read = crate::ladder::read_pointer(
        &ctx.net,
        &key,
        author,
        named,
        pin_channel::manifest_url_in,
        None,
    )
    .await;
    let (url, served, freshness) = match read {
        Pointer::Url {
            url,
            served,
            freshness,
        } => (url, served, freshness),
        Pointer::Deleted => {
            miss(
                crate::gone::PointerSeen::Deleted,
                crate::gone::DirectorySeen::NotRead,
                false,
            )
            .await;
            return logged(
                &channel_id,
                ChannelVisit::Gone {
                    why: crate::gone::Why::Deleted,
                },
            );
        }
        Pointer::Nothing(missed) => {
            // An absent pointer means something only against the author's directory, read
            // now.
            let (pointer, directory) = match &missed {
                Missed::Absent => (
                    crate::gone::PointerSeen::Absent,
                    crate::discover::directory_seen(
                        &crate::discover::listed_now(&ctx.net, author, &channel_id).await,
                    ),
                ),
                Missed::Unknown(_) => (
                    crate::gone::PointerSeen::Unknown,
                    crate::gone::DirectorySeen::NotRead,
                ),
            };
            if let crate::gone::Verdict::Gone(why) = miss(pointer, directory, false).await {
                return logged(&channel_id, ChannelVisit::Gone { why });
            }
            let held =
                crate::ladder::held_manifest_url(&ctx.doc, &ctx.blobs, ctx.author_id, &channel_id)
                    .await;
            match crate::ladder::fall_back(missed, held) {
                Pointer::Url {
                    url,
                    served,
                    freshness,
                } => (url, served, freshness),
                Pointer::Nothing(Missed::Unknown(reason)) => {
                    return logged(&channel_id, ChannelVisit::Unreachable { reason })
                }
                Pointer::Deleted | Pointer::Nothing(Missed::Absent) => {
                    return logged(&channel_id, ChannelVisit::Absent)
                }
            }
        }
    };

    let visit = match reading
        .open(&url, served, pin_channel::Kind::Manifest)
        .await
    {
        Opened::Payload(json) => {
            let (Ok(value), Ok(manifest)) = (
                serde_json::from_str::<serde_json::Value>(&json),
                serde_json::from_str::<ChannelManifest>(&json),
            ) else {
                return ChannelVisit::Unreachable {
                    reason: "manifest will not parse".into(),
                };
            };
            if manifest.version != pin_manifest::CHANNEL_MANIFEST_VERSION {
                return ChannelVisit::Unreachable {
                    reason: format!("unsupported channel manifest version {}", manifest.version),
                };
            }
            let ((conversations_url, conversations), (tallies_url, tallies)) =
                n0_future::future::zip(reading.conversations(&manifest), reading.tallies()).await;
            if !own {
                let seen = Seen::Manifest {
                    manifest: &manifest,
                    manifest_url: Some(&url),
                    conversations: conversations.as_ref(),
                    conversations_url: conversations_url.as_deref(),
                    tallies_url: tallies_url.as_deref(),
                };
                record_channel(
                    ctx,
                    channel_key,
                    author,
                    own_did,
                    seen,
                    now_iso,
                    view,
                    freshness == Freshness::Fresh,
                )
                .await;
                let named = people_named(Some(&manifest), conversations.as_ref(), author, own_did);
                crate::discover::ask_about_unread(
                    ctx,
                    author,
                    named.into_keys().collect(),
                    crate::Priority::Seen,
                )
                .await;
            }
            ChannelVisit::Read {
                manifest: value,
                tallies,
                conversations,
                freshness,
            }
        }
        Opened::KeyNotHeld(_) if member => ChannelVisit::Opening,
        Opened::KeyNotHeld(blob) => {
            match pin_channel::open_profile(channel_key, &blob, pin_channel::Signer::Author(author))
            {
                Ok(Some(json)) => {
                    let Ok(profile) = serde_json::from_str::<serde_json::Value>(&json) else {
                        return ChannelVisit::Unreachable {
                            reason: "profile will not parse".into(),
                        };
                    };
                    let seen = Seen::Profile(&profile);
                    record_channel(
                        ctx,
                        channel_key,
                        author,
                        own_did,
                        seen,
                        now_iso,
                        view,
                        freshness == Freshness::Fresh,
                    )
                    .await;
                    let followers = reading.follower_count().await;
                    ChannelVisit::MembersOnly {
                        profile,
                        followers,
                        freshness,
                    }
                }
                Ok(None) => ChannelVisit::NotInvited,
                Err(reason) => ChannelVisit::Unreachable { reason },
            }
        }
        // A current pointer names a current object, so that object missing counts; a held
        // URL is two commits from being reclaimed by keep-two, so it never does.
        Opened::Failed(reason)
            if freshness == Freshness::Fresh && pin_sia::is_object_not_held(&reason) =>
        {
            let verdict = miss(
                crate::gone::PointerSeen::Current,
                crate::gone::DirectorySeen::NotRead,
                true,
            )
            .await;
            match verdict {
                crate::gone::Verdict::Gone(why) => ChannelVisit::Gone { why },
                _ => ChannelVisit::Unreachable {
                    reason: pin_channel::gone_if_not_found(reason),
                },
            }
        }
        Opened::Failed(reason) => ChannelVisit::Unreachable {
            reason: pin_channel::gone_if_not_found(reason),
        },
    };
    // Whoever's channel this is was looked at too: their whole server — profile, every other
    // channel, everybody those name — goes on the queue at `Seen`. Read even when held, since
    // a read of an unmoved server costs lookups and nothing else.
    if !own
        && matches!(
            visit,
            ChannelVisit::Read { .. } | ChannelVisit::MembersOnly { .. }
        )
    {
        ctx.asks.resolve(author, crate::Priority::Seen);
    }
    logged(&channel_id, visit)
}

/// Log what a visit came to, and hand it back.
fn logged(channel_id: &str, visit: ChannelVisit) -> ChannelVisit {
    let held = |freshness: &Freshness| match freshness {
        Freshness::Fresh => "",
        Freshness::Held => " (held: the pointer named nothing)",
    };
    let what = match &visit {
        ChannelVisit::Read { freshness, .. } => format!("read{}", held(freshness)),
        ChannelVisit::MembersOnly { freshness, .. } => format!("members only{}", held(freshness)),
        ChannelVisit::NotInvited => "not invited".into(),
        ChannelVisit::Opening => "opening".into(),
        ChannelVisit::Absent => "absent".into(),
        ChannelVisit::Gone { why } => format!("gone: {why:?}"),
        ChannelVisit::Unreachable { reason } => format!("unreachable: {reason}"),
    };
    log::info!(
        "curator visit: {} {what}",
        channel_id.chars().take(8).collect::<String>()
    );
    visit
}

/// One channel's reads, all against the same author and the same choice of endpoint.
struct Reading<'a, N> {
    net: &'a N,
    holdings: &'a crate::Holdings<'a>,
    channel_key: &'a [u8; 32],
    author: &'a str,
    named: bool,
    /// The conversations URL this identity read last, for when their pointer names none.
    held_conversations: Option<String>,
    /// The tallies URL this identity read last, likewise.
    held_tallies: Option<String>,
}

/// What opening one of a channel's objects came to.
enum Opened {
    Payload(String),
    /// The object is the author's and opens with nothing this identity holds — a channel
    /// only members may read. The blob, for its profile.
    KeyNotHeld(String),
    Failed(String),
}

impl<N: crate::net::Network> Reading<'_, N> {
    /// Open the object at `url`: the one the author's instance served beside the pointer
    /// first, and the one downloaded from `url` when there was none or it would not open.
    async fn open(&self, url: &str, served: Option<Vec<u8>>, kind: pin_channel::Kind) -> Opened {
        if let Some(blob) = served.and_then(|b| String::from_utf8(b).ok()) {
            match crate::open_channel_object(
                self.holdings,
                self.channel_key,
                &blob,
                kind,
                self.author,
            )
            .await
            {
                Ok((json, _)) => return Opened::Payload(json),
                Err(e) if key_not_held(&e) => return Opened::KeyNotHeld(blob),
                Err(_) => {}
            }
        }
        let bytes = match self.net.download(url).await {
            Ok(bytes) => bytes,
            Err(reason) => return Opened::Failed(reason),
        };
        let Ok(blob) = String::from_utf8(bytes) else {
            return Opened::Failed("object is not text".into());
        };
        match crate::open_channel_object(self.holdings, self.channel_key, &blob, kind, self.author)
            .await
        {
            Ok((json, _)) => Opened::Payload(json),
            Err(e) if key_not_held(&e) => Opened::KeyNotHeld(blob),
            Err(reason) => Opened::Failed(reason),
        }
    }

    /// Where the channel's conversations are published: `Ok(None)` when it publishes none,
    /// with the object the author's instance served beside the pointer, if any. `Err` when
    /// nobody answered.
    ///
    /// Through the ladder, so a pointer that names nothing falls to the URL read last.
    async fn conversations_pointer(&self) -> Result<(Option<String>, Option<Vec<u8>>), String> {
        let key = pin_channel::conversations_locator_key(self.channel_key)?;
        match crate::ladder::read_pointer(
            self.net,
            &key,
            self.author,
            self.named,
            pin_channel::conversations_url_in,
            self.held_conversations.clone(),
        )
        .await
        {
            Pointer::Url { url, served, .. } => Ok((Some(url), served)),
            Pointer::Deleted | Pointer::Nothing(Missed::Absent) => Ok((None, None)),
            Pointer::Nothing(Missed::Unknown(reason)) => Err(reason),
        }
    }

    /// The conversations at `url`, by subject, or `None` when they would not open.
    async fn open_conversations(
        &self,
        url: &str,
        served: Option<Vec<u8>>,
    ) -> Option<BTreeMap<String, Conversation>> {
        match self
            .open(url, served, pin_channel::Kind::Conversations)
            .await
        {
            Opened::Payload(json) => serde_json::from_str(&json).ok(),
            _ => None,
        }
    }

    /// Every conversation the channel publishes, by subject, with the object they were read
    /// from. Empty with no object when it publishes none — which the manifest says, so a
    /// channel nobody has commented on costs no pointer read; `None` when they could not be
    /// read, which says nothing about who commented.
    async fn conversations(
        &self,
        manifest: &ChannelManifest,
    ) -> (Option<String>, Option<BTreeMap<String, Conversation>>) {
        if manifest.conversations != Some(true) {
            return (None, Some(BTreeMap::new()));
        }
        let Ok((url, served)) = self.conversations_pointer().await else {
            return (None, None);
        };
        let Some(url) = url else {
            return (None, Some(BTreeMap::new()));
        };
        let read = self.open_conversations(&url, served).await;
        (Some(url), read)
    }

    /// Every count the channel publishes, by subject: its posts', its comments' and its own,
    /// with the object they were read from. Empty with no object when it publishes none;
    /// `None` when they could not be read.
    ///
    /// Through the ladder, so a pointer that names nothing falls to the URL read last.
    async fn tallies(&self) -> (Option<String>, Option<BTreeMap<String, serde_json::Value>>) {
        let Ok(key) = pin_channel::tallies_locator_key(self.channel_key) else {
            return (None, None);
        };
        let (url, served) = match crate::ladder::read_pointer(
            self.net,
            &key,
            self.author,
            self.named,
            pin_channel::tallies_url_in,
            self.held_tallies.clone(),
        )
        .await
        {
            Pointer::Url { url, served, .. } => (url, served),
            Pointer::Deleted | Pointer::Nothing(Missed::Absent) => {
                return (None, Some(BTreeMap::new()))
            }
            Pointer::Nothing(Missed::Unknown(_)) => return (None, None),
        };
        let read = match self.open(&url, served, pin_channel::Kind::Tallies).await {
            Opened::Payload(json) => serde_json::from_str(&json).ok(),
            _ => None,
        };
        (read.is_some().then_some(url), read)
    }

    /// How many follow a channel this identity may not read, from the verified head of its
    /// tallies. `None` when none are published, when their head carries no count (a channel
    /// anyone may read), or when they would not read.
    async fn follower_count(&self) -> Option<u64> {
        let key = pin_channel::tallies_locator_key(self.channel_key).ok()?;
        let (url, served) = match crate::ladder::read_pointer(
            self.net,
            &key,
            self.author,
            self.named,
            pin_channel::tallies_url_in,
            self.held_tallies.clone(),
        )
        .await
        {
            Pointer::Url { url, served, .. } => (url, served),
            _ => return None,
        };
        let blob = match served.and_then(|b| String::from_utf8(b).ok()) {
            Some(blob) => blob,
            None => String::from_utf8(self.net.download(&url).await.ok()?).ok()?,
        };
        pin_channel::open_follower_count(
            self.channel_key,
            &blob,
            pin_channel::Signer::Author(self.author),
        )
        .ok()
        .flatten()
    }
}

/// Whether opening failed because this identity holds no key for a members-only channel,
/// after the author's signature over the head verified. The two strings `open_channel_object`
/// produces for it; see `isKeyNotHeld` in the frontend's `channelLocator.ts`.
fn key_not_held(err: &str) -> bool {
    err.contains("no read key for epoch") || err.contains("no content key held")
}

/// Everybody a channel names, and how: its author, the authors it reposts, who its posts and
/// comments mention, and who commented. Never this identity.
pub fn people_named(
    manifest: Option<&ChannelManifest>,
    conversations: Option<&BTreeMap<String, Conversation>>,
    author: &str,
    own_did: &str,
) -> BTreeMap<String, BTreeSet<How>> {
    let mut people: BTreeMap<String, BTreeSet<How>> = BTreeMap::new();
    let mut add = |did: &str, how: How| {
        if did != own_did && !did.is_empty() {
            people.entry(did.to_string()).or_default().insert(how);
        }
    };
    add(author, How::Author);
    if let Some(manifest) = manifest {
        for repost in manifest.reposts.iter().flatten() {
            add(&repost.did_dht, How::Reposted);
        }
        for item in &manifest.items {
            for facet in item.facets.iter().flatten() {
                for feature in &facet.features {
                    if feature.type_ == pin_engagement::FEATURE_MENTION {
                        add(&feature.did, How::Mentioned);
                    }
                }
            }
        }
    }
    for conversation in conversations.into_iter().flat_map(|c| c.values()) {
        for (did, how) in in_conversation(conversation) {
            add(&did, how);
        }
    }
    people
}

/// Everybody in one conversation: who commented, and whom their comments mention.
fn in_conversation(conversation: &Conversation) -> Vec<(String, How)> {
    let mut out = Vec::new();
    for comment in &conversation.comments {
        out.push((comment.actor.clone(), How::Commented));
        for facet in &comment.facets {
            for feature in &facet.features {
                if feature.type_ == pin_engagement::FEATURE_MENTION {
                    out.push((feature.did.clone(), How::Mentioned));
                }
            }
        }
    }
    out
}

/// The dids in one conversation, as `in_conversation` finds them.
pub(crate) fn people_in_conversation(conversation: &Conversation) -> Vec<String> {
    in_conversation(conversation)
        .into_iter()
        .map(|(did, _)| did)
        .collect()
}

fn into_list(people: BTreeMap<String, BTreeSet<How>>) -> Vec<Named> {
    people
        .into_iter()
        .map(|(did, how)| Named { did, how })
        .collect()
}

/// The day of an ISO timestamp, `YYYY-MM-DD`.
fn day_of(now_iso: &str) -> String {
    now_iso.chars().take(10).collect()
}

/// What a visit read of a channel, which its sighting is made from.
pub enum Seen<'a> {
    /// Its manifest, and its conversations by subject — `None` when they would not read,
    /// which says nothing about who commented.
    Manifest {
        manifest: &'a ChannelManifest,
        /// The manifest object read, when known.
        manifest_url: Option<&'a str>,
        conversations: Option<&'a BTreeMap<String, Conversation>>,
        /// The conversations object read, when `conversations` is `Some`; `None` there means
        /// it publishes none.
        conversations_url: Option<&'a str>,
        /// The tallies object read; `None` when they were not read, which keeps the one held.
        tallies_url: Option<&'a str>,
    },
    /// Only its profile: a channel only members may read.
    Profile(&'a serde_json::Value),
}

/// The sighting a read leaves over the one held, or `None` when it would say nothing new.
///
/// `viewed` is whether a screen opened it: only then do the view fields move, and a new day
/// counts another day. Conversations that would not read carry the held record's commenters
/// over, with the object they came from, since failing to read them says nothing about who
/// commented. The rule `record_channel` writes by, and the one the integration tier's fake
/// visit applies.
///
/// `fresh` is whether the pointer named what was read now. Only a fresh read clears what
/// `crate::gone` was watching for; one read from a URL held since says nothing about it.
#[allow(clippy::too_many_arguments)]
pub fn sighting_after(
    held: Option<&ChannelSighting>,
    seen: Seen<'_>,
    channel_key: &[u8; 32],
    author: &str,
    own_did: &str,
    now_iso: &str,
    viewed: bool,
    fresh: bool,
) -> Option<ChannelSighting> {
    let read_tallies = match &seen {
        Seen::Manifest { tallies_url, .. } => tallies_url.map(str::to_string),
        Seen::Profile(_) => None,
    };
    let (name, visibility, comments, mut people, keep_commenters, manifest_url, mut conv_url) =
        match seen {
            Seen::Manifest {
                manifest,
                manifest_url,
                conversations,
                conversations_url,
                ..
            } => (
                manifest.name.clone(),
                manifest.visibility,
                Some(manifest.comments == Some(true)),
                people_named(Some(manifest), conversations, author, own_did),
                conversations.is_none(),
                manifest_url.map(str::to_string),
                conversations_url.map(str::to_string),
            ),
            Seen::Profile(profile) => (
                profile
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or_default()
                    .to_string(),
                profile
                    .get("visibility")
                    .and_then(|v| serde_json::from_value(v.clone()).ok()),
                None,
                people_named(None, None, author, own_did),
                false,
                None,
                None,
            ),
        };
    if let Some(held) = held.filter(|_| keep_commenters) {
        for named in &held.people {
            if named.how.contains(&How::Commented) {
                people
                    .entry(named.did.clone())
                    .or_default()
                    .insert(How::Commented);
            }
        }
        conv_url = held.conversations_url.clone();
    }
    let tallies_url = read_tallies.or_else(|| held.and_then(|h| h.tallies_url.clone()));
    let (looked_on, days_visited) = match (viewed, held) {
        (true, held) => {
            let today = day_of(now_iso);
            let days = held.map_or(0, |h| h.days_visited)
                + u32::from(held.and_then(|h| h.looked_on.as_deref()) != Some(today.as_str()));
            (Some(today), days)
        }
        (false, Some(held)) => (held.looked_on.clone(), held.days_visited),
        (false, None) => (None, 0),
    };
    let sighting = ChannelSighting {
        channel_key: pin_crypto::channel_key_to_base64(channel_key),
        name,
        author: author.to_string(),
        visibility,
        comments,
        people: into_list(people),
        looked_on,
        days_visited,
        manifest_url,
        conversations_url: conv_url,
        tallies_url,
        watch: match (fresh, held) {
            (false, Some(held)) => held.watch.clone(),
            _ => crate::gone::Watch::default(),
        },
        gone: match (fresh, held) {
            (false, Some(held)) => held.gone.clone(),
            _ => None,
        },
    };
    (held != Some(&sighting)).then_some(sighting)
}

/// What a visit read that opened nothing comes to: the verdict `crate::gone` gives it against
/// the held sighting's watch, and the sighting that leaves, or `None` when nothing moved. The
/// visit holds K itself, so a directory not listing the channel never settles it alone; a
/// channel never sighted has no watch to keep, so only the marker settles it. The rule
/// `visit_channel` judges by, and the one the integration tier's fake visit applies.
pub fn visit_miss(
    held: Option<&ChannelSighting>,
    pointer: crate::gone::PointerSeen,
    directory: crate::gone::DirectorySeen,
    object_missing: bool,
    now: i64,
) -> (crate::gone::Verdict, Option<ChannelSighting>) {
    let watch = held.map(|s| s.watch.clone()).unwrap_or_default();
    let verdict = crate::gone::judge(
        crate::gone::Seen {
            pointer,
            directory,
            key_elsewhere: true,
            object_missing,
        },
        &watch,
        now,
    );
    let moved = held.and_then(|h| sighting_missed(h, &verdict, now));
    (verdict, moved)
}

/// The sighting a visit that opened nothing leaves over the one held, by what
/// `crate::gone` judged, or `None` when nothing moved. Gone keeps the first reason it was
/// judged gone for; only a read that opens it clears it (`sighting_after`).
pub fn sighting_missed(
    held: &ChannelSighting,
    verdict: &crate::gone::Verdict,
    now: i64,
) -> Option<ChannelSighting> {
    let mut moved = held.clone();
    match verdict {
        crate::gone::Verdict::Gone(why) if moved.gone.is_none() => {
            moved.watch = crate::gone::Watch::default();
            moved.gone = Some(SightingGone {
                why: *why,
                since: now,
            });
        }
        crate::gone::Verdict::Gone(_) | crate::gone::Verdict::There => {}
        crate::gone::Verdict::Undecided(watch) => moved.watch = watch.clone(),
    }
    (&moved != held).then_some(moved)
}

/// Judge the sightings of channels their author's directory, read now, no longer lists
/// (`crate::gone`). A channel whose key this identity also holds from a watch or a membership
/// is not stopped by that, so it is left as it is. Settings that will not read decide nothing.
pub(crate) async fn judge_unadvertised(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    channel_ids: &[String],
    now: i64,
) {
    let Ok(settings) = crate::read_settings(doc, blobs, author_id, app_key).await else {
        return;
    };
    for channel_id in channel_ids {
        let rkey = pin_derive::sighting_channel_rkey(channel_id);
        let Some(held) = read_sighting::<ChannelSighting>(doc, blobs, author_id, &rkey).await
        else {
            continue;
        };
        let watched = settings
            .subscriptions
            .iter()
            .any(|s| &s.channel_id == channel_id);
        let member = matches!(
            crate::read_record(
                doc,
                blobs,
                author_id,
                pin_derive::MEMBERSHIP_COLLECTION,
                channel_id,
            )
            .await,
            Ok(Some(_))
        );
        let verdict = crate::gone::judge(
            crate::gone::Seen {
                pointer: crate::gone::PointerSeen::Unknown,
                directory: crate::gone::DirectorySeen::Omits,
                key_elsewhere: watched || member,
                object_missing: false,
            },
            &held.watch,
            now,
        );
        if let Some(moved) = sighting_missed(&held, &verdict, now) {
            write_sighting(doc, author_id, &rkey, &moved).await;
        }
        if matches!(verdict, crate::gone::Verdict::Gone(_)) {
            if let Some(k) = pin_crypto::channel_key_from_base64(&held.channel_key) {
                crate::held::release_channel(doc, blobs, author_id, &k).await;
            }
        }
    }
}

/// The person sighting a visit leaves over the one held, or `None` when it would say
/// nothing new: a second look the same day.
pub fn person_sighting_after(
    held: Option<&PersonSighting>,
    now_iso: &str,
) -> Option<PersonSighting> {
    let looked_on = day_of(now_iso);
    let days_visited = match held {
        Some(held) => held.days_visited + u32::from(held.looked_on != looked_on),
        None => 1,
    };
    let fresh = PersonSighting {
        looked_on,
        days_visited,
    };
    (held != Some(&fresh)).then_some(fresh)
}

/// Write the sighting a read leaves, when it says anything new.
async fn record_channel<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    channel_key: &[u8; 32],
    author: &str,
    own_did: &str,
    seen: Seen<'_>,
    now_iso: &str,
    viewed: bool,
    fresh: bool,
) {
    let rkey = pin_derive::sighting_channel_rkey(&pin_crypto::channel_id(channel_key));
    let held: Option<ChannelSighting> =
        read_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, &rkey).await;
    if let Some(fresh) = sighting_after(
        held.as_ref(),
        seen,
        channel_key,
        author,
        own_did,
        now_iso,
        viewed,
        fresh,
    ) {
        write_sighting(&ctx.doc, ctx.author_id, &rkey, &fresh).await;
    }
}

/// What the queue's read of one channel came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChannelRead {
    /// Its manifest was read, and its conversations when they would open.
    Read,
    /// Both its pointers still name what the held sighting was read from: nothing fetched.
    Unchanged,
    /// Only its profile: a channel only members may read.
    Profile,
    /// Not readable from here — nothing published, no key, or nobody answered.
    Not,
}

/// Every channel a person's directory names, read down: the queue's server read, after the
/// person. Each channel's sighting is written and everybody it names is queued.
///
/// One channel after another, on the connection the person's read just warmed.
pub(crate) async fn read_channels<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    author: &str,
    channels: &[crate::discover::DirectoryChannel],
    now_iso: &str,
) -> Vec<ChannelRead> {
    let mut out = Vec::new();
    for channel in channels {
        let Some(key) = pin_crypto::channel_key_from_base64(&channel.key) else {
            out.push(ChannelRead::Not);
            continue;
        };
        out.push(read_channel(ctx, own_did, &key, author, now_iso).await);
    }
    out
}

/// The queue's read of one channel: its manifest and conversations, skipped when both
/// pointers still name what the held sighting was read from. Writes the sighting with no
/// view and queues everybody the channel names, at [`crate::discover::NAMED_BY_A_READ`].
pub(crate) async fn read_channel<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    channel_key: &[u8; 32],
    author: &str,
    now_iso: &str,
) -> ChannelRead {
    if author == own_did {
        return ChannelRead::Not;
    }
    let channel_id = pin_crypto::channel_id(channel_key);
    let holdings = crate::Holdings {
        doc: Some((&ctx.doc, &ctx.blobs, ctx.author_id)),
        app_key: Some(&ctx.app_key),
    };
    let member = matches!(
        crate::read_record(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            pin_derive::MEMBERSHIP_COLLECTION,
            &channel_id,
        )
        .await,
        Ok(Some(_))
    );
    let reading = Reading {
        net: &ctx.net,
        holdings: &holdings,
        channel_key,
        author,
        named: member,
        // Fresh answers only: nothing here is shown, and a held URL would read as unchanged.
        held_conversations: None,
        held_tallies: None,
    };
    let Ok(key) = pin_channel::manifest_locator_key(channel_key) else {
        return ChannelRead::Not;
    };
    // Through the ladder with nothing held: a held URL would read as unchanged.
    let (url, served) = match crate::ladder::read_pointer(
        &ctx.net,
        &key,
        author,
        member,
        pin_channel::manifest_url_in,
        None,
    )
    .await
    {
        Pointer::Url { url, served, .. } => (url, served),
        Pointer::Deleted | Pointer::Nothing(_) => return ChannelRead::Not,
    };
    // Unchanged when the manifest is the one last read and so are the conversations. A
    // manifest that last read with no conversations says the same now, since the first
    // publish of a channel's conversations recommits its manifest (see `own_manifest`); only
    // one that had some needs its pointer read to tell.
    let held = channel_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, &channel_id).await;
    let mut pointer = None;
    if let Some(held) = held
        .as_ref()
        .filter(|h| h.manifest_url.as_deref() == Some(url.as_str()))
    {
        let unchanged = match &held.conversations_url {
            None => true,
            Some(held_conv) => {
                let read = reading.conversations_pointer().await;
                let same = matches!(&read, Ok((Some(c), _)) if c == held_conv);
                pointer = Some(read);
                same
            }
        };
        if unchanged {
            let people = held.people.iter().map(|n| n.did.clone()).collect();
            crate::discover::ask_about_unread(
                ctx,
                author,
                people,
                crate::discover::NAMED_BY_A_READ,
            )
            .await;
            return ChannelRead::Unchanged;
        }
    }
    match reading
        .open(&url, served, pin_channel::Kind::Manifest)
        .await
    {
        Opened::Payload(json) => {
            let Ok(manifest) = serde_json::from_str::<ChannelManifest>(&json) else {
                return ChannelRead::Not;
            };
            if manifest.version != pin_manifest::CHANNEL_MANIFEST_VERSION {
                return ChannelRead::Not;
            }
            let pointer = match pointer {
                _ if manifest.conversations != Some(true) => Ok((None, None)),
                Some(read) => read,
                None => reading.conversations_pointer().await,
            };
            let (conv_url, conversations) = match pointer {
                Ok((Some(conv_url), conv_served)) => {
                    let read = reading.open_conversations(&conv_url, conv_served).await;
                    (Some(conv_url), read)
                }
                Ok((None, _)) => (None, Some(BTreeMap::new())),
                Err(_) => (None, None),
            };
            let named = people_named(Some(&manifest), conversations.as_ref(), author, own_did);
            let seen = Seen::Manifest {
                manifest: &manifest,
                manifest_url: Some(&url),
                conversations: conversations.as_ref(),
                conversations_url: conv_url.as_deref(),
                tallies_url: None,
            };
            record_channel(
                ctx,
                channel_key,
                author,
                own_did,
                seen,
                now_iso,
                false,
                true,
            )
            .await;
            crate::discover::ask_about_unread(
                ctx,
                author,
                named.into_keys().collect(),
                crate::discover::NAMED_BY_A_READ,
            )
            .await;
            ChannelRead::Read
        }
        Opened::KeyNotHeld(blob) => {
            let Ok(Some(json)) =
                pin_channel::open_profile(channel_key, &blob, pin_channel::Signer::Author(author))
            else {
                return ChannelRead::Not;
            };
            let Ok(profile) = serde_json::from_str::<serde_json::Value>(&json) else {
                return ChannelRead::Not;
            };
            let seen = Seen::Profile(&profile);
            record_channel(
                ctx,
                channel_key,
                author,
                own_did,
                seen,
                now_iso,
                false,
                true,
            )
            .await;
            ChannelRead::Profile
        }
        Opened::Failed(_) => ChannelRead::Not,
    }
}

/// Record that a person's profile was looked at today.
pub(crate) async fn record_person(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    did: &str,
    now_iso: &str,
) {
    let rkey = pin_derive::sighting_person_rkey(did);
    let held: Option<PersonSighting> = read_sighting(doc, blobs, author_id, &rkey).await;
    if let Some(fresh) = person_sighting_after(held.as_ref(), now_iso) {
        write_sighting(doc, author_id, &rkey, &fresh).await;
    }
}

async fn read_sighting<T: serde::de::DeserializeOwned>(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    rkey: &str,
) -> Option<T> {
    let bytes = crate::read_record(doc, blobs, author_id, pin_derive::SIGHTING_COLLECTION, rkey)
        .await
        .ok()
        .flatten()?;
    serde_json::from_slice(&bytes).ok()
}

async fn write_sighting<T: Serialize>(doc: &Doc, author_id: AuthorId, rkey: &str, value: &T) {
    let Ok(bytes) = serde_json::to_vec(value) else {
        return;
    };
    if let Err(e) =
        crate::write_record(doc, author_id, pin_derive::SIGHTING_COLLECTION, rkey, bytes).await
    {
        log::warn!("curator visit: could not record sighting {rkey}: {e}");
    }
}

/// A channel's sighting, when one is held.
pub async fn channel_sighting(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    channel_id: &str,
) -> Option<ChannelSighting> {
    read_sighting(
        doc,
        blobs,
        author_id,
        &pin_derive::sighting_channel_rkey(channel_id),
    )
    .await
}

/// What this identity knows of a channel: whose it is and whether it is public. The rules a
/// comment on one of its posts follows — whether it is sealed, whether it names the post's
/// author in the clear — are decided from this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownChannel {
    pub author: Option<String>,
    pub visibility: Option<ChannelVisibility>,
}

/// What this identity knows of a channel right now, in the order the frontend's
/// `knownChannel` asks: one of its own, else the manifest it holds for a channel it reads,
/// else what a visit recorded, else nothing. A manifest wins over a sighting because it is
/// kept current, where a sighting is as old as the last visit.
pub async fn known_channel(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    channel_id: &str,
) -> Option<KnownChannel> {
    let settings = crate::settings::read(doc, blobs, author_id, app_key)
        .await
        .ok()
        .flatten();
    if let Some(settings) = &settings {
        if let Some(own) = settings
            .own_channels
            .iter()
            .find(|c| c.channel_id == channel_id)
        {
            return Some(KnownChannel {
                author: Some(crate::own_did(app_key)),
                visibility: serde_json::from_value(serde_json::Value::String(
                    own.record.visibility.clone(),
                ))
                .ok(),
            });
        }
        let view = crate::SettingsView::from(settings);
        let reading = crate::reading::read_now(doc, blobs, author_id, &view).await;
        if let Some(c) = reading.channels.iter().find(|c| c.channel_id == channel_id) {
            if let Some(author) = &c.did_dht {
                if let Some(m) = crate::open_cached_manifest(
                    doc,
                    blobs,
                    author_id,
                    app_key,
                    channel_id,
                    &c.channel_key,
                    author,
                )
                .await
                {
                    return Some(KnownChannel {
                        author: Some(author.clone()),
                        visibility: m.visibility,
                    });
                }
            }
        }
    }
    channel_sighting(doc, blobs, author_id, channel_id)
        .await
        .map(|s| KnownChannel {
            author: Some(s.author),
            visibility: s.visibility,
        })
}

/// A person's sighting, when one is held.
pub async fn person_sighting(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    did: &str,
) -> Option<PersonSighting> {
    read_sighting(
        doc,
        blobs,
        author_id,
        &pin_derive::sighting_person_rkey(did),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{ChannelVisit, How};
    use crate::testnet::{Identity, World};

    /// Whose channels these are, and their keys.
    const AUTHOR: [u8; 32] = [9u8; 32];
    const OPEN: [u8; 32] = [5u8; 32];
    const CLOSED: [u8; 32] = [6u8; 32];

    const MENTIONED: &str = "did:dht:mentioned";
    const REPOSTED: &str = "did:dht:reposted";
    const COMMENTER: &str = "did:dht:commenter";
    const NAMED_IN_COMMENT: &str = "did:dht:namedincomment";

    fn mention(did: &str) -> serde_json::Value {
        serde_json::json!([{
            "index": { "byteStart": 0, "byteEnd": 4 },
            "features": [{ "$type": "pin.mention", "did": did }],
        }])
    }

    /// A manifest with one post mentioning somebody and one repost of somebody else's.
    fn manifest(visibility: &str, comments: bool, mentioning: &str) -> String {
        serde_json::json!({
            "version": 1,
            "name": "theirs",
            "description": "",
            "authorPubkey": "",
            "publishedAt": "2026-10-01T00:00:00.000Z",
            "visibility": visibility,
            "comments": comments,
            "items": [{
                "id": "obj-1",
                "itemURL": "sia://post-1",
                "type": "text",
                "title": "",
                "summary": "@you look",
                "publishedAt": "2026-10-01T00:00:01.000Z",
                "mimeType": "text/plain",
                "byteSize": 9,
                "facets": mention(mentioning),
            }],
            "reposts": [{
                "didDht": REPOSTED,
                "channelID": "elsewhere",
                "publishedAt": "2026-09-01T00:00:00.000Z",
                "repostedAt": "2026-10-01T00:00:02.000Z",
            }],
        })
        .to_string()
    }

    /// One post's conversation: one comment, by somebody, naming somebody else.
    fn conversations(commenter: &str, naming: &str) -> String {
        serde_json::json!({
            "subject-1": {
                "comments": [{
                    "kind": "comment",
                    "actor": commenter,
                    "subject": "subject-1",
                    "version": "v",
                    "createdAt": "2026-10-01T00:00:03.000Z",
                    "sig": "sig",
                    "body": "@them hi",
                    "facets": mention(naming),
                }],
                "updatedAt": "2026-10-01T00:00:04.000Z",
                "withheld": [],
            }
        })
        .to_string()
    }

    /// Put a channel's manifest, and its conversations when given, on the fake network. The
    /// manifest says whether there are conversations, as the author's commit makes it say.
    fn publish(
        world: &std::sync::Arc<World>,
        k: &[u8; 32],
        members_only: bool,
        manifest_url: &str,
        manifest_json: &str,
        conversations: Option<(&str, &str)>,
    ) {
        let manifest_json =
            &crate::own_manifest::stamp_conversations(manifest_json, conversations.is_some())
                .unwrap();
        let sealing = pin_channel::author_sealing_at(&AUTHOR, k, 1, members_only);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Manifest,
            manifest_json.as_bytes(),
        )
        .expect("seal");
        world.put_blob(manifest_url, blob.into_bytes());
        world.put_packet(
            &pin_channel::manifest_locator_key(k).unwrap(),
            pin_channel::manifest_records(manifest_url),
        );
        if let Some((url, json)) = conversations {
            let blob =
                pin_channel::seal(&sealing, pin_channel::Kind::Conversations, json.as_bytes())
                    .expect("seal");
            world.put_blob(url, blob.into_bytes());
            world.put_packet(
                &pin_channel::conversations_locator_key(k).unwrap(),
                pin_channel::conversations_records(url),
            );
        }
    }

    /// A CHANNEL WHOSE MANIFEST SAYS NO CONVERSATIONS HAS ITS POINTER LEFT UNREAD: the pointer
    /// is there and names somebody, and the visit names only what the manifest does.
    #[tokio::test]
    async fn a_manifest_without_conversations_leaves_their_pointer_unread() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        // The same channel, its manifest committed again before any conversations were.
        publish(
            &world,
            &OPEN,
            false,
            "sia://m2",
            &manifest("public", true, MENTIONED),
            None,
        );

        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        assert!(matches!(visit, ChannelVisit::Read { .. }), "{visit:?}");
        let sighting = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(how_of(&sighting, COMMENTER), Vec::<How>::new());
        assert_eq!(sighting.conversations_url, None);
    }

    /// When the sighting's entry was last written, or `None` when there is none.
    async fn written_at(who: &Identity, k: &[u8; 32]) -> Option<u64> {
        let key = pin_derive::record_key(
            pin_derive::SIGHTING_COLLECTION,
            &pin_derive::sighting_channel_rkey(&pin_crypto::channel_id(k)),
        );
        who.doc
            .get_exact(who.author_id, key, false)
            .await
            .unwrap()
            .map(|entry| entry.timestamp())
    }

    async fn held(who: &Identity, k: &[u8; 32]) -> Option<super::ChannelSighting> {
        super::channel_sighting(
            &who.doc,
            &who.blobs,
            who.author_id,
            &pin_crypto::channel_id(k),
        )
        .await
    }

    fn how_of(sighting: &super::ChannelSighting, did: &str) -> Vec<How> {
        sighting
            .people
            .iter()
            .find(|n| n.did == did)
            .map(|n| n.how.iter().copied().collect())
            .unwrap_or_default()
    }

    /// A CHANNEL OPENED IS RECORDED WITH EVERYBODY IT NAMES, ONCE A DAY.
    ///
    /// John opens a public channel he does not read. He gets its manifest, and the Curator
    /// records the channel with its key, that its posts take comments, and everybody it
    /// names: its author, the author it reposts, who its post mentions, who commented and who
    /// that comment mentions. A second visit the same day writes nothing. The next day counts
    /// a second day, and a visit whose conversations would not read keeps the commenters it
    /// already knew.
    #[tokio::test]
    async fn a_channel_opened_is_recorded_with_everybody_it_names_once_a_day() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        let tallies = serde_json::json!({ "subject-1": { "kinds": { "like": { "count": 2 } } } });
        let sealing = pin_channel::author_sealing_at(&AUTHOR, &OPEN, 1, false);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Tallies,
            tallies.to_string().as_bytes(),
        )
        .expect("seal");
        world.put_blob("sia://t1", blob.into_bytes());
        world.put_packet(
            &pin_channel::tallies_locator_key(&OPEN).unwrap(),
            pin_channel::tallies_records("sia://t1"),
        );

        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        let ChannelVisit::Read {
            manifest,
            tallies: shown_tallies,
            conversations: shown_conversations,
            freshness,
        } = visit
        else {
            panic!("read: {visit:?}");
        };
        assert_eq!(freshness, super::Freshness::Fresh);
        assert_eq!(manifest["name"], "theirs");
        // What the page shows beside the posts comes back with them.
        assert_eq!(
            shown_tallies.expect("tallies read")["subject-1"],
            tallies["subject-1"]
        );
        let shown_conversations = shown_conversations.expect("conversations read");
        assert_eq!(
            shown_conversations["subject-1"].comments[0].actor,
            COMMENTER
        );

        let sighting = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(
            sighting.channel_key,
            pin_crypto::channel_key_to_base64(&OPEN)
        );
        assert_eq!(
            (
                sighting.author.as_str(),
                sighting.comments,
                sighting.days_visited
            ),
            (author.as_str(), Some(true), 1)
        );
        assert_eq!(sighting.looked_on.as_deref(), Some("2026-10-21"));
        assert_eq!(how_of(&sighting, &author), vec![How::Author]);
        assert_eq!(how_of(&sighting, REPOSTED), vec![How::Reposted]);
        assert_eq!(how_of(&sighting, MENTIONED), vec![How::Mentioned]);
        assert_eq!(how_of(&sighting, COMMENTER), vec![How::Commented]);
        assert_eq!(how_of(&sighting, NAMED_IN_COMMENT), vec![How::Mentioned]);
        assert_eq!(sighting.people.len(), 5);
        // And the author was asked about the people it names whom john has not read.
        let mut unread = vec![
            COMMENTER.to_string(),
            MENTIONED.to_string(),
            NAMED_IN_COMMENT.to_string(),
            REPOSTED.to_string(),
        ];
        unread.sort();
        assert_eq!(
            world.asked.lock().unwrap().first().cloned(),
            Some((author.clone(), unread))
        );

        let first = written_at(&john, &OPEN).await;
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T18:00:00.000Z").await;
        assert_eq!(
            written_at(&john, &OPEN).await,
            first,
            "a second visit the same day writes nothing"
        );

        world.drop_blob("sia://c1");
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-22T09:00:00.000Z").await;
        let next = held(&john, &OPEN).await.unwrap();
        assert_eq!(
            (next.looked_on.as_deref(), next.days_visited),
            (Some("2026-10-22"), 2)
        );
        assert_eq!(
            how_of(&next, COMMENTER),
            vec![How::Commented],
            "conversations that would not read say nothing about who commented"
        );
    }

    /// A post or comment that names this identity does not put it among the people its
    /// sighting names.
    #[tokio::test]
    async fn a_sighting_never_names_this_identity() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", false, &john.did),
            Some(("sia://c1", &conversations(&john.did, &john.did))),
        );
        super::visit_channel(
            &john.discover_ctx(),
            &john.did,
            &OPEN,
            &author,
            "2026-10-21T10:00:00.000Z",
        )
        .await;
        let sighting = held(&john, &OPEN).await.unwrap();
        assert_eq!(sighting.comments, Some(false));
        assert!(how_of(&sighting, &john.did).is_empty());
    }

    /// Put the author's directory on the fake network, advertising `channels`.
    fn publish_author(world: &std::sync::Arc<World>, channels: &[(&[u8; 32], Option<&str>)]) {
        let listed: Vec<serde_json::Value> = channels
            .iter()
            .map(|(k, visibility)| {
                let mut entry = serde_json::json!({
                    "channelID": pin_crypto::channel_id(k),
                    "key": pin_crypto::channel_key_to_base64(k),
                    "name": "theirs",
                });
                if let Some(v) = visibility {
                    entry["visibility"] = serde_json::json!(v);
                }
                entry
            })
            .collect();
        world.publish(
            &crate::own_did(&AUTHOR),
            "sia://author-dir",
            serde_json::json!({ "channels": listed }),
        );
    }

    /// Queue the author and read down whatever that reaches.
    async fn read_down(
        who: &Identity,
        ctx: &crate::DiscoverContext<crate::testnet::FakeNetwork>,
        now: &str,
    ) -> crate::queue::Drained {
        ctx.asks
            .resolve(&crate::own_did(&AUTHOR), crate::Priority::Refresh);
        crate::queue::drain_ready(ctx, &who.did, now).await
    }

    /// A CHANNEL ITS AUTHOR'S DIRECTORY STOPS LISTING IS JUDGED GONE ON ITS SIGHTING, read
    /// now and no longer advertised — unless its key is held another way. A channel the
    /// directory never listed is left alone: its absence says nothing.
    #[tokio::test]
    async fn a_channel_dropped_from_its_authors_directory_is_judged_on_its_sighting() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        john.set_settings(serde_json::json!({})).await;
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&OPEN, Some("public"))]);
        read_down(&john, &ctx, "2026-10-21T10:00:00.000Z").await;
        assert!(held(&john, &OPEN).await.expect("sighted").gone.is_none());

        // A directory that moves and still lists it leaves it alone.
        world.publish(
            &crate::own_did(&AUTHOR),
            "sia://author-dir-renamed",
            serde_json::json!({ "channels": [{
                "channelID": pin_crypto::channel_id(&OPEN),
                "key": pin_crypto::channel_key_to_base64(&OPEN),
                "name": "renamed",
                "visibility": "public",
            }] }),
        );
        read_down(&john, &ctx, "2026-10-21T10:30:00.000Z").await;
        assert!(held(&john, &OPEN).await.expect("sighted").gone.is_none());

        world.publish(
            &crate::own_did(&AUTHOR),
            "sia://author-dir-2",
            serde_json::json!({ "channels": [] }),
        );
        read_down(&john, &ctx, "2026-10-21T11:00:00.000Z").await;
        assert_eq!(
            held(&john, &OPEN).await.expect("kept").gone.map(|g| g.why),
            Some(crate::gone::Why::Unadvertised)
        );
    }

    /// ONE ALSO WATCHED IS NOT: the watch holds the key it was given, so the directory no
    /// longer listing the channel does not stop it being read.
    #[tokio::test]
    async fn a_watched_channel_dropped_from_its_authors_directory_is_left_alone() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        john.set_settings(serde_json::json!({
            "subscriptions": [{
                "channelID": pin_crypto::channel_id(&OPEN),
                "channelKey": pin_crypto::channel_key_to_base64(&OPEN),
                "didDht": crate::own_did(&AUTHOR),
            }],
        }))
        .await;
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&OPEN, Some("public"))]);
        read_down(&john, &ctx, "2026-10-21T10:00:00.000Z").await;
        world.publish(
            &crate::own_did(&AUTHOR),
            "sia://author-dir-2",
            serde_json::json!({ "channels": [] }),
        );
        read_down(&john, &ctx, "2026-10-21T11:00:00.000Z").await;
        assert_eq!(held(&john, &OPEN).await.expect("kept").gone, None);
    }

    /// READING SOMEBODY READS DOWN THEIR SERVER. The queue reads the author, then the channel
    /// their directory advertises, records its sighting with everybody it names and no view,
    /// and queues those people — who are then read in the same drain.
    #[tokio::test]
    async fn a_person_read_reads_down_their_channels_with_no_view() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        publish_author(&world, &[(&OPEN, None)]);
        world.publish(COMMENTER, "sia://commenter-dir", serde_json::json!({}));

        let drained = read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;
        assert_eq!(drained.channels, [super::ChannelRead::Read]);
        assert_eq!(
            drained.new,
            [crate::own_did(&AUTHOR), COMMENTER.to_string()],
            "the author, then the one person the channel names who publishes"
        );
        assert_eq!(drained.unreachable, 3, "the other three publish nothing");

        let sighting = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(
            (sighting.looked_on.as_deref(), sighting.days_visited),
            (None, 0)
        );
        assert_eq!(sighting.manifest_url.as_deref(), Some("sia://m1"));
        assert_eq!(sighting.conversations_url.as_deref(), Some("sia://c1"));
        assert_eq!(sighting.people.len(), 5);
    }

    /// The queue's read leaves the conversations pointer unread too when the manifest says
    /// there are none, so the commenter it names is never queued.
    #[tokio::test]
    async fn a_queue_read_leaves_an_unflagged_conversations_pointer_unread() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        publish(
            &world,
            &OPEN,
            false,
            "sia://m2",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&OPEN, None)]);
        world.publish(COMMENTER, "sia://commenter-dir", serde_json::json!({}));

        let drained = read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;
        assert_eq!(drained.channels, [super::ChannelRead::Read]);
        assert_eq!(drained.new, [crate::own_did(&AUTHOR)]);
        let sighting = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(sighting.conversations_url, None);
    }

    /// AN UNCHANGED CHANNEL COSTS ITS TWO LOOKUPS AND NOTHING ELSE: both pointers still name
    /// what the sighting was read from, so neither object is fetched — they are dropped here
    /// to prove it — and the sighting is not rewritten.
    #[tokio::test]
    async fn an_unchanged_channel_is_not_downloaded_again() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        publish_author(&world, &[(&OPEN, None)]);
        read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;
        let first = written_at(&john, &OPEN).await;
        world.drop_blob("sia://m1");
        world.drop_blob("sia://c1");

        let again = read_down(&john, &ctx, "2026-10-24T11:00:00.000Z").await;
        assert_eq!(again.channels, [super::ChannelRead::Unchanged]);
        assert_eq!(written_at(&john, &OPEN).await, first);
    }

    /// THE QUEUE READS FRESH ONLY. Once the pointer names nothing, the URL the sighting holds
    /// is not read in its place: it would read as unchanged, and the queue would stop
    /// looking. Neither the old manifest nor a deleted marker counts as a read.
    #[tokio::test]
    async fn the_queue_reads_nothing_from_a_held_url() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&OPEN, None)]);
        read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;
        let first = written_at(&john, &OPEN).await;

        let manifest_key = pin_channel::manifest_locator_key(&OPEN).unwrap();
        world.put_packet(&manifest_key, vec![]);
        let expired = read_down(&john, &ctx, "2026-10-24T11:00:00.000Z").await;
        assert_eq!(expired.channels, [super::ChannelRead::Not]);
        assert_eq!(written_at(&john, &OPEN).await, first);

        world.put_packet(
            &manifest_key,
            pin_channel::manifest_records(pin_channel::DELETED_POINTER),
        );
        let deleted = read_down(&john, &ctx, "2026-10-24T12:00:00.000Z").await;
        assert_eq!(deleted.channels, [super::ChannelRead::Not]);
    }

    /// A VIEW IS THE SCREEN'S AND ONLY THE SCREEN'S. A visit after the queue's read sets the
    /// view; the queue's next read, of a manifest that moved, keeps it and moves nothing else
    /// about it.
    #[tokio::test]
    async fn the_queue_never_moves_a_view_and_a_visit_always_does() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&OPEN, None)]);
        read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;

        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-24T12:00:00.000Z").await;
        let viewed = held(&john, &OPEN).await.unwrap();
        assert_eq!(
            (viewed.looked_on.as_deref(), viewed.days_visited),
            (Some("2026-10-24"), 1)
        );
        assert_eq!(viewed.manifest_url.as_deref(), Some("sia://m1"));

        publish(
            &world,
            &OPEN,
            false,
            "sia://m2",
            &manifest("public", false, MENTIONED),
            None,
        );
        let again = read_down(&john, &ctx, "2026-10-26T10:00:00.000Z").await;
        assert_eq!(again.channels, [super::ChannelRead::Read]);
        let after = held(&john, &OPEN).await.unwrap();
        assert_eq!(
            (after.looked_on.as_deref(), after.days_visited),
            (Some("2026-10-24"), 1)
        );
        assert_eq!(after.comments, Some(false), "and the rest did move");
    }

    /// A READ NO PAGE LANDED ON COUNTS NO VIEW. `read_channel_now` — a portal in a feed, a pin
    /// of something in the channel — reads it as a visit does and records what it names, and
    /// leaves the view alone; a visit then sets it.
    #[tokio::test]
    async fn a_read_now_records_the_channel_and_no_view() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );

        let read =
            super::read_channel_now(&ctx, &john.did, &OPEN, &author, "2026-10-24T12:00:00.000Z")
                .await;
        assert!(matches!(read, super::ChannelVisit::Read { .. }));
        let recorded = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(recorded.manifest_url.as_deref(), Some("sia://m1"));
        assert_eq!((recorded.looked_on, recorded.days_visited), (None, 0));

        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-24T13:00:00.000Z").await;
        let viewed = held(&john, &OPEN).await.unwrap();
        assert_eq!(
            (viewed.looked_on.as_deref(), viewed.days_visited),
            (Some("2026-10-24"), 1)
        );
    }

    /// VISITING A CHANNEL READS DOWN ITS AUTHOR. Opening one of their channels queues them,
    /// and their server read reaches their other channel too — the one just opened costing
    /// nothing, since nothing in it has moved.
    #[tokio::test]
    async fn a_channel_visit_reads_down_its_author() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        const OTHER: [u8; 32] = [8u8; 32];
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        publish(
            &world,
            &OTHER,
            false,
            "sia://m3",
            &manifest("public", true, REPOSTED),
            None,
        );
        publish_author(&world, &[(&OPEN, None), (&OTHER, None)]);

        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-25T10:00:00.000Z").await;
        assert!(ctx.asks.queue().holds(&author), "the author is queued");

        let drained = crate::queue::drain_ready(&ctx, &john.did, "2026-10-25T10:00:01.000Z").await;
        assert_eq!(
            drained.channels,
            [super::ChannelRead::Unchanged, super::ChannelRead::Read],
            "the one just opened unchanged, the other read"
        );
        let other = held(&john, &OTHER)
            .await
            .expect("their other channel recorded");
        assert_eq!(other.looked_on, None, "and not as looked at");
    }

    /// A channel only members may read is read down to its profile.
    #[tokio::test]
    async fn a_members_only_channel_is_read_down_to_its_profile() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let ctx = john.discover_ctx();
        publish(
            &world,
            &CLOSED,
            true,
            "sia://m2",
            &manifest("private", true, MENTIONED),
            None,
        );
        publish_author(&world, &[(&CLOSED, Some("private"))]);
        let drained = read_down(&john, &ctx, "2026-10-24T10:00:00.000Z").await;
        assert_eq!(drained.channels, [super::ChannelRead::Profile]);
        let sighting = held(&john, &CLOSED).await.expect("recorded");
        assert_eq!((sighting.comments, sighting.looked_on), (None, None));
    }

    /// A CHANNEL ONLY MEMBERS MAY READ IS RECORDED FROM ITS PROFILE ALONE.
    ///
    /// Its head opens with K and its posts do not: the page gets the profile, and the
    /// sighting names the author and says nothing about comments — which reads as closed.
    /// Nothing published, or nobody answering, records nothing.
    #[tokio::test]
    async fn a_members_only_channel_is_recorded_from_its_profile_and_nothing_else_is() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &CLOSED,
            true,
            "sia://m2",
            &manifest("private", true, MENTIONED),
            None,
        );

        let visit = super::visit_channel(
            &ctx,
            &john.did,
            &CLOSED,
            &author,
            "2026-10-21T10:00:00.000Z",
        )
        .await;
        let ChannelVisit::MembersOnly {
            profile,
            followers,
            freshness,
        } = visit
        else {
            panic!("members only: {visit:?}");
        };
        assert_eq!(freshness, super::Freshness::Fresh);
        assert_eq!(profile["name"], "theirs");
        assert_eq!(followers, None, "no tallies published, so no count");
        let sighting = held(&john, &CLOSED).await.expect("recorded");
        assert_eq!(sighting.comments, None);
        assert_eq!(
            sighting.visibility,
            Some(pin_manifest::ChannelVisibility::Private)
        );
        assert_eq!(sighting.people.len(), 1);
        assert_eq!(how_of(&sighting, &author), vec![How::Author]);

        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        assert_eq!(visit, ChannelVisit::Absent);
        assert!(held(&john, &OPEN).await.is_none());

        world.make_unreachable(&pin_channel::manifest_locator_key(&OPEN).unwrap());
        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        assert!(
            matches!(visit, ChannelVisit::Unreachable { .. }),
            "{visit:?}"
        );
        assert!(held(&john, &OPEN).await.is_none());
    }

    /// A NON-MEMBER OF A PRIVATE CHANNEL IS TOLD HOW MANY FOLLOW IT, from the head of its
    /// tallies, which opens with K while their body does not.
    #[tokio::test]
    async fn a_members_only_visit_carries_the_follower_count_in_the_tallies_head() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &CLOSED,
            true,
            "sia://m2",
            &manifest("private", true, MENTIONED),
            None,
        );
        let sealing = pin_channel::author_sealing_at(&AUTHOR, &CLOSED, 1, true);
        let tallies = pin_channel::seal_tallies(&sealing, b"{}", Some(7)).expect("seal");
        world.put_blob("sia://t2", tallies.into_bytes());
        world.put_packet(
            &pin_channel::tallies_locator_key(&CLOSED).unwrap(),
            pin_channel::tallies_records("sia://t2"),
        );

        let visit = super::visit_channel(
            &ctx,
            &john.did,
            &CLOSED,
            &author,
            "2026-10-21T10:00:00.000Z",
        )
        .await;
        let ChannelVisit::MembersOnly { followers, .. } = visit else {
            panic!("members only: {visit:?}");
        };
        assert_eq!(followers, Some(7));
    }

    /// A SECRET CHANNEL SHOWS A NON-MEMBER NOTHING, AND A MEMBER WAITING ON ITS KEY IS TOLD SO.
    ///
    /// Neither leaves a sighting: a non-member of a secret channel learns nothing about it,
    /// and a member's channel is recorded once its key opens it.
    #[tokio::test]
    async fn a_secret_channel_is_not_invited_or_opening_and_neither_is_recorded() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &CLOSED,
            true,
            "sia://m3",
            &manifest("secret", true, MENTIONED),
            None,
        );

        let visit = super::visit_channel(
            &ctx,
            &john.did,
            &CLOSED,
            &author,
            "2026-10-21T10:00:00.000Z",
        )
        .await;
        assert_eq!(visit, ChannelVisit::NotInvited);
        assert!(held(&john, &CLOSED).await.is_none());

        crate::write_record(
            &john.doc,
            john.author_id,
            pin_derive::MEMBERSHIP_COLLECTION,
            &pin_crypto::channel_id(&CLOSED),
            b"{}".to_vec(),
        )
        .await
        .unwrap();
        let visit = super::visit_channel(
            &ctx,
            &john.did,
            &CLOSED,
            &author,
            "2026-10-21T10:00:00.000Z",
        )
        .await;
        assert_eq!(visit, ChannelVisit::Opening);
        assert!(held(&john, &CLOSED).await.is_none());
    }

    /// A profile landed on is recorded as looked at, once a day.
    #[tokio::test]
    async fn a_profile_landed_on_is_recorded_once_a_day() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let carol = crate::own_did(&AUTHOR);
        world.publish(
            &carol,
            "sia://carol-dir",
            serde_json::json!({
                "profile": { "$type": "dev.sia.pin.profile", "username": "carol" },
                "channels": [],
            }),
        );
        let ctx = john.discover_ctx();
        for at in [
            "2026-10-21T10:00:00.000Z",
            "2026-10-21T11:00:00.000Z",
            "2026-10-23T10:00:00.000Z",
        ] {
            crate::visit_person(&ctx, &john.did, &carol, at).await;
        }
        let sighting = super::person_sighting(&john.doc, &john.blobs, john.author_id, &carol)
            .await
            .expect("recorded");
        assert_eq!(
            (sighting.looked_on.as_str(), sighting.days_visited),
            ("2026-10-23", 2)
        );
    }

    /// AN AUTHOR GONE OFFLINE LEAVES THEIR CHANNEL READABLE FROM WHAT WAS READ BEFORE.
    ///
    /// John opens a channel, which records where its manifest and conversations were read
    /// from. The author goes offline long enough for every pointer to expire, so the DHT
    /// answers that nothing is published; the objects are still on Sia. Opening the channel
    /// again reads them — manifest, conversations and counts — from the URLs held, says so,
    /// and names the same commenters. The same
    /// when nobody answers at all.
    #[tokio::test]
    async fn an_expired_pointer_reads_the_manifest_held() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            Some(("sia://c1", &conversations(COMMENTER, NAMED_IN_COMMENT))),
        );
        let tallies = serde_json::json!({ "subject-1": { "kinds": { "like": { "count": 2 } } } });
        let sealing = pin_channel::author_sealing_at(&AUTHOR, &OPEN, 1, false);
        let blob = pin_channel::seal(
            &sealing,
            pin_channel::Kind::Tallies,
            tallies.to_string().as_bytes(),
        )
        .expect("seal");
        world.put_blob("sia://t1", blob.into_bytes());
        let tallies_key = pin_channel::tallies_locator_key(&OPEN).unwrap();
        world.put_packet(&tallies_key, pin_channel::tallies_records("sia://t1"));
        let first =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        assert!(
            matches!(
                first,
                ChannelVisit::Read {
                    freshness: super::Freshness::Fresh,
                    ..
                }
            ),
            "{first:?}"
        );

        let manifest_key = pin_channel::manifest_locator_key(&OPEN).unwrap();
        let conversations_key = pin_channel::conversations_locator_key(&OPEN).unwrap();
        world.put_packet(&manifest_key, vec![]);
        world.put_packet(&conversations_key, vec![]);
        world.put_packet(&tallies_key, vec![]);
        let expired =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-22T10:00:00.000Z").await;
        let ChannelVisit::Read {
            manifest,
            conversations,
            tallies: shown_tallies,
            freshness,
        } = expired
        else {
            panic!("read from what is held: {expired:?}");
        };
        assert_eq!(freshness, super::Freshness::Held);
        assert_eq!(manifest["name"], "theirs");
        assert!(
            conversations
                .expect("conversations read")
                .contains_key("subject-1"),
            "the held conversations"
        );
        assert_eq!(
            shown_tallies.expect("tallies read")["subject-1"],
            tallies["subject-1"],
            "the held tallies"
        );
        let sighting = held(&john, &OPEN).await.expect("recorded");
        assert_eq!(how_of(&sighting, COMMENTER), vec![How::Commented]);
        assert_eq!(sighting.tallies_url.as_deref(), Some("sia://t1"));

        world.make_unreachable(&manifest_key);
        let unanswered =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-22T10:00:00.000Z").await;
        assert!(
            matches!(
                unanswered,
                ChannelVisit::Read {
                    freshness: super::Freshness::Held,
                    ..
                }
            ),
            "{unanswered:?}"
        );
    }

    /// A CHANNEL ITS AUTHOR DELETED READS AS DELETED, held manifest or not.
    #[tokio::test]
    async fn a_deleted_channel_reads_as_deleted() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        // Packets held for its pointers, to put back were they read absent (`crate::held`).
        let held_keys = [
            pin_channel::manifest_locator_key(&OPEN).unwrap(),
            pin_channel::tallies_locator_key(&OPEN).unwrap(),
        ];
        for key in &held_keys {
            crate::write_record(
                &john.doc,
                john.author_id,
                pin_derive::HELD_PACKET_COLLECTION,
                key,
                b"packet".to_vec(),
            )
            .await
            .unwrap();
        }
        world.put_packet(
            &pin_channel::manifest_locator_key(&OPEN).unwrap(),
            pin_channel::manifest_records(pin_channel::DELETED_POINTER),
        );
        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-22T10:00:00.000Z").await;
        assert_eq!(
            visit,
            ChannelVisit::Gone {
                why: crate::gone::Why::Deleted
            }
        );
        for key in &held_keys {
            let kept = crate::read_record(
                &john.doc,
                &john.blobs,
                john.author_id,
                pin_derive::HELD_PACKET_COLLECTION,
                key,
            )
            .await
            .unwrap();
            assert_eq!(kept, None, "a channel judged gone is never put back");
        }
        let sighting = held(&john, &OPEN).await.expect("kept");
        assert_eq!(
            sighting.gone.map(|g| g.why),
            Some(crate::gone::Why::Deleted)
        );
        assert_eq!(sighting.name, "theirs", "the sighting keeps what it had");
    }

    /// AN UNLISTED CHANNEL WHOSE POINTER IS ABSENT TWICE A KEEP-ALIVE APART, WHILE ITS
    /// AUTHOR'S DIRECTORY ANSWERS, IS GONE. The first absence shows what was read last.
    #[tokio::test]
    async fn an_unlisted_channel_absent_twice_while_its_author_runs_is_gone() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish_author(&world, &[]);
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        world.put_packet(&pin_channel::manifest_locator_key(&OPEN).unwrap(), vec![]);

        let first =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:10:00.000Z").await;
        assert!(
            matches!(
                first,
                ChannelVisit::Read {
                    freshness: super::Freshness::Held,
                    ..
                }
            ),
            "{first:?}"
        );
        let second =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:40:00.000Z").await;
        assert_eq!(
            second,
            ChannelVisit::Gone {
                why: crate::gone::Why::Unpublished
            }
        );

        // And a read that opens it again clears the verdict.
        publish(
            &world,
            &OPEN,
            false,
            "sia://m2",
            &manifest("public", true, MENTIONED),
            None,
        );
        let back =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T11:00:00.000Z").await;
        assert!(matches!(back, ChannelVisit::Read { .. }), "{back:?}");
        let sighting = held(&john, &OPEN).await.expect("kept");
        assert_eq!((sighting.gone, sighting.watch), (None, Default::default()));
    }

    /// A CURRENT POINTER WHOSE OBJECT IS MISSING AN HOUR APART IS GONE.
    #[tokio::test]
    async fn a_current_pointers_object_missing_an_hour_apart_is_gone() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        world.drop_blob("sia://m1");
        let first =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:10:00.000Z").await;
        assert!(
            matches!(first, ChannelVisit::Unreachable { .. }),
            "{first:?}"
        );
        let second =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T11:10:00.000Z").await;
        assert_eq!(
            second,
            ChannelVisit::Gone {
                why: crate::gone::Why::ObjectMissing
            }
        );
    }

    /// A HELD URL WHOSE OBJECT IS GONE NEVER COUNTS AS MISSING: keep-two reclaims it two
    /// commits on, whatever the channel is doing now.
    #[tokio::test]
    async fn a_held_urls_missing_object_is_never_gone() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish_author(&world, &[(&OPEN, Some("public"))]);
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        world.put_packet(&pin_channel::manifest_locator_key(&OPEN).unwrap(), vec![]);
        world.drop_blob("sia://m1");
        for at in ["2026-10-21T10:10:00.000Z", "2026-10-21T12:10:00.000Z"] {
            let visit = super::visit_channel(&ctx, &john.did, &OPEN, &author, at).await;
            assert!(
                matches!(visit, ChannelVisit::Unreachable { .. }),
                "{visit:?}"
            );
        }
        assert_eq!(held(&john, &OPEN).await.expect("kept").gone, None);
    }

    /// A SIGHTING JUDGED GONE KEEPS THE FIRST REASON, and a verdict that moves nothing
    /// writes nothing.
    #[tokio::test]
    async fn a_gone_sighting_keeps_its_first_reason() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        publish(
            &world,
            &OPEN,
            false,
            "sia://m1",
            &manifest("public", true, MENTIONED),
            None,
        );
        super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        let read = held(&john, &OPEN).await.expect("sighted");
        let deleted = crate::gone::Verdict::Gone(crate::gone::Why::Deleted);
        let gone = super::sighting_missed(&read, &deleted, 7).expect("moved");
        assert_eq!(
            gone.gone,
            Some(super::SightingGone {
                why: crate::gone::Why::Deleted,
                since: 7
            })
        );
        let again = crate::gone::Verdict::Gone(crate::gone::Why::Unpublished);
        assert_eq!(super::sighting_missed(&gone, &again, 9), None);
        assert_eq!(
            super::sighting_missed(&read, &crate::gone::Verdict::There, 9),
            None
        );
    }

    /// A CHANNEL NEVER READ AND NOT PUBLISHED IS ABSENT: nothing held to fall back on.
    #[tokio::test]
    async fn a_channel_never_read_and_not_published_is_absent() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let author = crate::own_did(&AUTHOR);
        let ctx = john.discover_ctx();
        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        assert_eq!(visit, ChannelVisit::Absent);
    }
}
