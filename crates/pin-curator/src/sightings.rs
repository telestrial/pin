//! What this identity has looked at: the channels it opened and the people whose profiles it
//! landed on, each with the people it names.
//!
//! A page landing on a channel reads it here, through the crawl's network, and what it read
//! is recorded as it passes — so the read a page needs and the record the Curator keeps are
//! one read. The record collects EVERY reference the channel makes (its author, the authors
//! it reposts, the people its posts and comments mention, everybody who commented), because
//! a reference written down is a person this Curator can go and read later and one dropped
//! is a person it cannot. Gathering is complete; resolving them is discovery's, under its
//! budget.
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

/// A channel this identity opened.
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
    /// The day it was last looked at, `YYYY-MM-DD`.
    #[serde(rename = "lookedOn")]
    pub looked_on: String,
    /// On how many days it has been looked at.
    #[serde(rename = "daysVisited")]
    pub days_visited: u32,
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
    /// Its manifest, as the channel's page renders it.
    Read { manifest: serde_json::Value },
    /// Only members may read its posts, and this identity is not one: its profile, which is
    /// what its page shows.
    MembersOnly { profile: serde_json::Value },
    /// Only members may see it at all, and this identity is not one.
    NotInvited,
    /// This identity holds a membership and has not yet climbed to the key it opens with.
    Opening,
    /// Somebody answered and nothing is published at its locator.
    Absent,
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
    };

    let key = match pin_channel::manifest_locator_key(channel_key) {
        Ok(key) => key,
        Err(reason) => return ChannelVisit::Unreachable { reason },
    };
    let (records, served) = match ctx.net.read_owned(&key, author, named).await {
        Ok(read) => read,
        Err(reason) => return ChannelVisit::Unreachable { reason },
    };
    let Some(url) = pin_channel::manifest_url_in(&records) else {
        return ChannelVisit::Absent;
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
            let conversations = reading.conversations().await;
            if !own {
                let seen = Seen::Manifest {
                    manifest: &manifest,
                    conversations: conversations.as_ref(),
                };
                record_channel(ctx, channel_key, author, own_did, seen, now_iso).await;
                let named = people_named(Some(&manifest), conversations.as_ref(), author, own_did);
                crate::discover::ask_about_unread(
                    ctx,
                    author,
                    named.into_keys().collect(),
                    crate::Priority::Seen,
                )
                .await;
            }
            ChannelVisit::Read { manifest: value }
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
                    record_channel(ctx, channel_key, author, own_did, seen, now_iso).await;
                    ChannelVisit::MembersOnly { profile }
                }
                Ok(None) => ChannelVisit::NotInvited,
                Err(reason) => ChannelVisit::Unreachable { reason },
            }
        }
        Opened::Failed(reason) => ChannelVisit::Unreachable { reason },
    };
    log::info!(
        "curator visit: {} {}",
        channel_id.chars().take(8).collect::<String>(),
        match &visit {
            ChannelVisit::Read { .. } => "read",
            ChannelVisit::MembersOnly { .. } => "members only",
            ChannelVisit::NotInvited => "not invited",
            ChannelVisit::Opening => "opening",
            ChannelVisit::Absent => "absent",
            ChannelVisit::Unreachable { .. } => "unreachable",
        }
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

    /// Every conversation the channel publishes, by subject. Empty when it publishes none;
    /// `None` when they could not be read, which says nothing about who commented.
    async fn conversations(&self) -> Option<BTreeMap<String, Conversation>> {
        let key = pin_channel::conversations_locator_key(self.channel_key).ok()?;
        let (records, served) = self
            .net
            .read_owned(&key, self.author, self.named)
            .await
            .ok()?;
        let Some(url) = pin_channel::conversations_url_in(&records) else {
            return Some(BTreeMap::new());
        };
        match self
            .open(&url, served, pin_channel::Kind::Conversations)
            .await
        {
            Opened::Payload(json) => serde_json::from_str(&json).ok(),
            _ => None,
        }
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
        for comment in &conversation.comments {
            add(&comment.actor, How::Commented);
            for facet in &comment.facets {
                for feature in &facet.features {
                    if feature.type_ == pin_engagement::FEATURE_MENTION {
                        add(&feature.did, How::Mentioned);
                    }
                }
            }
        }
    }
    people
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
        conversations: Option<&'a BTreeMap<String, Conversation>>,
    },
    /// Only its profile: a channel only members may read.
    Profile(&'a serde_json::Value),
}

/// The sighting a visit leaves over the one held, or `None` when it would say nothing new.
///
/// A new day counts another day. Conversations that would not read carry the held
/// record's commenters over, since failing to read them says nothing about who commented.
/// The rule `record_channel` writes by, and the one the integration tier's fake visit
/// applies.
pub fn sighting_after(
    held: Option<&ChannelSighting>,
    seen: Seen<'_>,
    channel_key: &[u8; 32],
    author: &str,
    own_did: &str,
    now_iso: &str,
) -> Option<ChannelSighting> {
    let (name, visibility, comments, mut people, keep_commenters) = match seen {
        Seen::Manifest {
            manifest,
            conversations,
        } => (
            manifest.name.clone(),
            manifest.visibility,
            Some(manifest.comments == Some(true)),
            people_named(Some(manifest), conversations, author, own_did),
            conversations.is_none(),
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
        ),
    };
    let looked_on = day_of(now_iso);
    let mut days_visited = 1;
    if let Some(held) = held {
        if keep_commenters {
            for named in &held.people {
                if named.how.contains(&How::Commented) {
                    people
                        .entry(named.did.clone())
                        .or_default()
                        .insert(How::Commented);
                }
            }
        }
        days_visited = held.days_visited + u32::from(held.looked_on != looked_on);
    }
    let fresh = ChannelSighting {
        channel_key: pin_crypto::channel_key_to_base64(channel_key),
        name,
        author: author.to_string(),
        visibility,
        comments,
        people: into_list(people),
        looked_on,
        days_visited,
    };
    (held != Some(&fresh)).then_some(fresh)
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

/// Write the sighting a visit leaves, when it says anything new.
async fn record_channel<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    channel_key: &[u8; 32],
    author: &str,
    own_did: &str,
    seen: Seen<'_>,
    now_iso: &str,
) {
    let rkey = pin_derive::sighting_channel_rkey(&pin_crypto::channel_id(channel_key));
    let held: Option<ChannelSighting> =
        read_sighting(&ctx.doc, &ctx.blobs, ctx.author_id, &rkey).await;
    if let Some(fresh) = sighting_after(held.as_ref(), seen, channel_key, author, own_did, now_iso)
    {
        write_sighting(&ctx.doc, ctx.author_id, &rkey, &fresh).await;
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

    /// Put a channel's manifest, and its conversations when given, on the fake network.
    fn publish(
        world: &std::sync::Arc<World>,
        k: &[u8; 32],
        members_only: bool,
        manifest_url: &str,
        manifest_json: &str,
        conversations: Option<(&str, &str)>,
    ) {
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

        let visit =
            super::visit_channel(&ctx, &john.did, &OPEN, &author, "2026-10-21T10:00:00.000Z").await;
        let ChannelVisit::Read { manifest } = visit else {
            panic!("read: {visit:?}");
        };
        assert_eq!(manifest["name"], "theirs");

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
        assert_eq!(sighting.looked_on, "2026-10-21");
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
            (next.looked_on.as_str(), next.days_visited),
            ("2026-10-22", 2)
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
        let ChannelVisit::MembersOnly { profile } = visit else {
            panic!("members only: {visit:?}");
        };
        assert_eq!(profile["name"], "theirs");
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
}
