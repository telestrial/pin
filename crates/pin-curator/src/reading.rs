//! Which channels this identity reads.
//!
//! Three relations put a channel in front of somebody, and each is one to one with the
//! thing it names. A WATCH is one channel, by the K a link gave. A FOLLOW OF A CHANNEL is one
//! public channel, by the K its author's directory advertises for it. A FOLLOW OF A PERSON
//! is their profile feed: the channels they advertise and have not taken off their profile,
//! which is the author deciding what the people following them receive. Nothing is copied
//! into the watches for either follow, so what an author changes reaches their followers on
//! the crawl's next reading of them, an unfollow leaves nothing behind to sweep, and it
//! never takes away a watch somebody made on its own.
//!
//! One function, compiled for both targets and exported to the frontend, because the pull
//! loop, the channel-doc sync and the feed all have to agree on this set, and a second
//! spelling of it is how they would come to disagree.
//!
//! An author this device cannot answer for — a person followed, or the author of a channel
//! followed, never read — is UNSETTLED rather than empty. They contribute nothing, and a
//! caller that
//! deletes by absence must not act on a set that has them in it: their channels are missing
//! because nobody has looked, not because they are gone.

use std::collections::{BTreeMap, HashSet};

use crate::discover::DirectoryRecord;
use crate::SettingsView;

/// One channel this identity reads.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReadChannel {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(rename = "channelKey")]
    pub channel_key: String,
    /// Whose it is. Absent on a watch made from a legacy link that named nobody.
    #[serde(rename = "didDht", skip_serializing_if = "Option::is_none")]
    pub did_dht: Option<String>,
    /// Set when the channel is here because its author is followed, rather than watched.
    /// Carries the name their directory gives it, for a row to show before the manifest
    /// is read.
    #[serde(rename = "followedName", skip_serializing_if = "Option::is_none")]
    pub followed_name: Option<String>,
}

/// The channels this identity reads, and whose feeds it could not work out.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Reading {
    pub channels: Vec<ReadChannel>,
    /// Followed people with no full record held. Their channels are absent from `channels`
    /// for want of a reading, so nothing may be deleted on the strength of that absence.
    pub unsettled: Vec<String>,
}

impl Reading {
    /// Whether the set is complete enough to delete by. See the module doc.
    pub fn settled(&self) -> bool {
        self.unsettled.is_empty()
    }
}

/// Watches first, then followed channels, then each followed person's profile feed, one
/// entry per channel.
///
/// A channel both watched and followed appears once, as the watch: the watch holds the key
/// this identity was actually given, and a later unfollow should not take away a channel
/// somebody chose on its own.
///
/// A followed channel its author's record does not list is not read: un-advertising it is
/// how its author takes it back from the people who found it through them. This
/// identity's own channels are left to the watch their creation made, since nothing
/// crawls this identity's own directory.
///
/// `held` is the crawl's record for each author followed, where one is held.
pub(crate) fn reading(
    settings: &SettingsView,
    held: &BTreeMap<String, DirectoryRecord>,
) -> Reading {
    let mut out = Reading::default();
    let mut seen: HashSet<String> = HashSet::new();

    for sub in &settings.subscriptions {
        if seen.insert(sub.channel_id.clone()) {
            out.channels.push(ReadChannel {
                channel_id: sub.channel_id.clone(),
                channel_key: sub.channel_key.clone(),
                did_dht: sub.did_dht.clone(),
                followed_name: None,
            });
        }
    }

    let own: HashSet<&str> = settings
        .my_channels
        .iter()
        .map(|c| c.channel_id.as_str())
        .collect();
    for (author, channel_id) in followed_channels(settings) {
        if own.contains(channel_id.as_str()) || seen.contains(&channel_id) {
            continue;
        }
        let Some(record) = held.get(&author) else {
            if !out.unsettled.contains(&author) {
                out.unsettled.push(author);
            }
            continue;
        };
        let Some(c) = record.channels.iter().find(|c| c.channel_id == channel_id) else {
            continue;
        };
        seen.insert(channel_id);
        out.channels.push(ReadChannel {
            channel_id: c.channel_id.clone(),
            channel_key: c.key.clone(),
            did_dht: Some(author),
            followed_name: Some(c.name.clone()),
        });
    }

    for did in &settings.handle_follows {
        let Some(record) = held.get(did) else {
            if !out.unsettled.contains(did) {
                out.unsettled.push(did.clone());
            }
            continue;
        };
        for c in &record.channels {
            // A private channel is listed for its page and readable only by its members,
            // so following its author does not read it.
            if c.show_on_profile == Some(false)
                || c.visibility.as_deref() == Some("private")
                || !seen.insert(c.channel_id.clone())
            {
                continue;
            }
            out.channels.push(ReadChannel {
                channel_id: c.channel_id.clone(),
                channel_key: c.key.clone(),
                did_dht: Some(did.clone()),
                followed_name: Some(c.name.clone()),
            });
        }
    }
    out
}

/// The public channel-follows in settings, as (author, channelID). An edge missing either is
/// skipped: it names nothing that could be read.
fn followed_channels(settings: &SettingsView) -> Vec<(String, String)> {
    settings
        .follows
        .iter()
        .filter_map(|edge| {
            let author = edge.get("didDht")?.as_str()?;
            let channel = edge.get("channelID")?.as_str()?;
            Some((author.to_string(), channel.to_string()))
        })
        .collect()
}

/// Every author whose record the reading set needs: people followed, and the authors of
/// channels followed.
fn authors(settings: &SettingsView) -> Vec<String> {
    let mut out: Vec<String> = settings.handle_follows.clone();
    for (author, _) in followed_channels(settings) {
        if !out.contains(&author) {
            out.push(author);
        }
    }
    out
}

/// [`reading`] over the crawl's held records, read out of the doc.
///
/// A record that will not read counts as not held, which lands its person in `unsettled`
/// — the direction that deletes nothing.
pub(crate) async fn read_now(
    doc: &iroh_docs::api::Doc,
    blobs: &iroh_blobs::api::Store,
    author_id: iroh_docs::AuthorId,
    settings: &SettingsView,
) -> Reading {
    let mut held = BTreeMap::new();
    for did in authors(settings) {
        if let Some(r) = crate::discover::read_directory(doc, blobs, author_id, &did).await {
            held.insert(did, r);
        }
    }
    reading(settings, &held)
}

/// [`reading`] across a JSON boundary: the frontend's settings shape in, the set out.
///
/// `held_json` is `{did: DirectoryRecord}` for whichever followed authors the caller holds a
/// record for — people followed, and the authors of channels followed; anyone missing from
/// it is unsettled.
pub fn reading_json(settings_json: &str, held_json: &str) -> Result<String, String> {
    let settings: SettingsView =
        serde_json::from_str(settings_json).map_err(|e| format!("settings: {e}"))?;
    let held: BTreeMap<String, DirectoryRecord> =
        serde_json::from_str(held_json).map_err(|e| format!("held: {e}"))?;
    serde_json::to_string(&reading(&settings, &held)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(json: &str) -> SettingsView {
        serde_json::from_str(json).expect("settings")
    }

    fn record(channels: &str) -> DirectoryRecord {
        serde_json::from_str(&format!(r#"{{"channels":{channels}}}"#)).expect("record")
    }

    fn ids(r: &Reading) -> Vec<&str> {
        r.channels.iter().map(|c| c.channel_id.as_str()).collect()
    }

    const ALICE: &str = "did:dht:alice";

    #[test]
    fn a_followed_person_contributes_what_their_profile_shows() {
        let s = settings(&format!(
            r#"{{"subscriptions":[{{"channelID":"w","channelKey":"kw"}}],"handleFollows":["{ALICE}"]}}"#
        ));
        let held = BTreeMap::from([(
            ALICE.to_string(),
            record(
                r#"[{"channelID":"a1","key":"k1","name":"One"},
                    {"channelID":"a2","key":"k2","name":"Off","showOnProfile":false},
                    {"channelID":"a3","key":"k3","name":"Three","showOnProfile":true},
                    {"channelID":"a4","key":"k4","name":"Members","visibility":"private"}]"#,
            ),
        )]);
        let r = reading(&s, &held);
        // A private channel is listed for its page, and following its author does not read it.
        assert_eq!(ids(&r), vec!["w", "a1", "a3"]);
        assert!(r.settled());
        assert_eq!(r.channels[1].did_dht.as_deref(), Some(ALICE));
        assert_eq!(r.channels[1].followed_name.as_deref(), Some("One"));
        assert_eq!(r.channels[0].followed_name, None);
    }

    #[test]
    fn a_watched_channel_stays_a_watch_when_its_author_is_followed_too() {
        // One entry, and the watch's: an unfollow must not take away a channel somebody
        // chose on its own, and the watch holds the key they were actually given.
        let s = settings(&format!(
            r#"{{"subscriptions":[{{"channelID":"a1","channelKey":"mine"}}],"handleFollows":["{ALICE}"]}}"#
        ));
        let held = BTreeMap::from([(
            ALICE.to_string(),
            record(r#"[{"channelID":"a1","key":"theirs","name":"One"}]"#),
        )]);
        let r = reading(&s, &held);
        assert_eq!(ids(&r), vec!["a1"]);
        assert_eq!(r.channels[0].channel_key, "mine");
        assert_eq!(r.channels[0].followed_name, None);
    }

    const BOB: &str = "did:dht:bob";

    #[test]
    fn a_followed_channel_is_read_by_the_key_its_authors_record_advertises() {
        let s = settings(&format!(
            r#"{{"follows":[{{"didDht":"{BOB}","channelID":"b1"}},{{"didDht":"{BOB}","channelID":"b9"}}]}}"#
        ));
        let held = BTreeMap::from([(
            BOB.to_string(),
            record(
                r#"[{"channelID":"b1","key":"kb1","name":"One","showOnProfile":false},
                    {"channelID":"b2","key":"kb2","name":"Two"}]"#,
            ),
        )]);
        let r = reading(&s, &held);
        // b2 is not followed; b9 is followed and no longer advertised, so its author has
        // taken it back. Taken off the profile does not stop a follow of the channel itself.
        assert_eq!(ids(&r), vec!["b1"]);
        assert_eq!(r.channels[0].channel_key, "kb1");
        assert_eq!(r.channels[0].did_dht.as_deref(), Some(BOB));
        assert!(r.settled());
    }

    #[test]
    fn a_followed_channel_whose_author_was_never_read_is_unsettled() {
        let s = settings(&format!(
            r#"{{"follows":[{{"didDht":"{BOB}","channelID":"b1"}},{{"didDht":"{BOB}","channelID":"b2"}}]}}"#
        ));
        let r = reading(&s, &BTreeMap::new());
        assert!(r.channels.is_empty());
        assert_eq!(r.unsettled, vec![BOB.to_string()], "once, however many");
    }

    #[test]
    fn a_followed_channel_also_watched_is_the_watch() {
        let s = settings(&format!(
            r#"{{"subscriptions":[{{"channelID":"b1","channelKey":"mine"}}],"follows":[{{"didDht":"{BOB}","channelID":"b1"}}]}}"#
        ));
        let r = reading(&s, &BTreeMap::new());
        // Read by the watch, so its author's record is not needed and nothing is unsettled.
        assert_eq!(ids(&r), vec!["b1"]);
        assert_eq!(r.channels[0].channel_key, "mine");
        assert!(r.settled());
    }

    #[test]
    fn a_follow_of_ones_own_channel_needs_no_record() {
        // Nothing crawls this identity's own directory, so reading an own channel through it
        // would leave the set unsettled forever.
        let me = "did:dht:me";
        let s = settings(&format!(
            r#"{{"myChannels":[{{"channelID":"m1"}}],"follows":[{{"didDht":"{me}","channelID":"m1"}}]}}"#
        ));
        let r = reading(&s, &BTreeMap::new());
        assert!(r.channels.is_empty());
        assert!(r.settled());
    }

    #[test]
    fn a_followed_person_never_read_is_unsettled_rather_than_empty() {
        let s = settings(&format!(r#"{{"handleFollows":["{ALICE}"]}}"#));
        let r = reading(&s, &BTreeMap::new());
        assert!(r.channels.is_empty());
        assert_eq!(r.unsettled, vec![ALICE.to_string()]);
        assert!(!r.settled());
    }

    #[test]
    fn a_record_with_no_channels_is_settled() {
        // Somebody who publishes nothing is an answer, and it is the one a person who
        // unadvertised every channel produces.
        let s = settings(&format!(r#"{{"handleFollows":["{ALICE}"]}}"#));
        let held = BTreeMap::from([(ALICE.to_string(), record("[]"))]);
        let r = reading(&s, &held);
        assert!(r.channels.is_empty());
        assert!(r.settled());
    }

    #[test]
    fn the_json_form_carries_the_field_names_the_frontend_reads() {
        let out = reading_json(
            &format!(
                r#"{{"subscriptions":[{{"channelID":"w","channelKey":"kw","didDht":"did:dht:w"}}],"handleFollows":["{ALICE}","did:dht:bob"]}}"#
            ),
            &format!(
                r#"{{"{ALICE}":{{"tier":"full","channels":[{{"channelID":"a1","key":"k1","name":"One"}}]}}}}"#
            ),
        )
        .expect("reading");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let keys = |i: usize| {
            let mut k: Vec<String> = v["channels"][i]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            k.sort();
            k
        };
        assert_eq!(keys(0), vec!["channelID", "channelKey", "didDht"]);
        assert_eq!(
            keys(1),
            vec!["channelID", "channelKey", "didDht", "followedName"]
        );
        assert_eq!(v["unsettled"], serde_json::json!(["did:dht:bob"]));
    }
}
