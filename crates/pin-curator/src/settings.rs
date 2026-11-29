//! This identity's settings: one record per entry, written only by the Curator's own
//! commands (`crate::api`) and read only through `read`, which assembles them.
//!
//! A start finishes what a crash left: the identity loop's first pass assembles the
//! directory from whatever the records hold and publishes it if its fingerprint moved, and
//! the engagement loop's first pass crawls.

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};

use crate::SettingsView;

// ---------------------------------------------------------------------------------------
// Settings as one record per entry.
//
// Each owned channel, watch, follow and dismissed invitation is its own record, and the
// profile and preferences one each, all sealed under the settings key. The Curator is the
// only writer, and `read` is the only way to read them, assembling the whole in ONE scan of
// the doc.
// ---------------------------------------------------------------------------------------

use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// One channel this identity authors, as its record holds it. The channelID is the rkey.
///
/// The name is kept here, unlike a watch's: it is not a copy of somebody else's data but
/// the owner's own, written by the same command that writes it into the manifest.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OwnChannelRecord {
    pub channel_key: String,
    pub name: String,
    pub created_at: String,
    /// `public`, `private` or `secret`, set at creation and never changed.
    pub visibility: String,
    /// Whether its posts belong on this identity's profile feed.
    pub show_on_profile: bool,
}

/// One channel this identity watches. The channelID is the rkey.
///
/// No name: a name is whatever the channel says now, so it is read from what the Curator
/// holds, never stored here to go stale.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WatchRecord {
    /// The channel's K, from the link the watch was made from.
    #[serde(rename = "channelKey")]
    pub channel_key: String,
    /// Who publishes it: every object read from it must be signed by this did.
    pub author: String,
    pub at: String,
}

/// One channel this identity follows in public. The channelID is the rkey. No key: a
/// public channel's key is found through its author's directory.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FollowChannelRecord {
    pub author: String,
    pub at: String,
}

/// When something was done: the whole value of a person-follow.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AtRecord {
    pub at: String,
}

/// An invitation turned down, keyed by its channel: which seating it was for, and when.
/// A member removed and invited back holds a new seating, and that invitation is offered
/// again — so a dismissal names the one it answered, not the channel alone.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DismissedRecord {
    #[serde(rename = "seatID")]
    pub seat_id: String,
    pub at: String,
}

/// This identity's profile.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(
        default,
        rename = "displayName",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, rename = "avatarURL", skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(default, rename = "coverURL", skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    /// When the save that set (or cleared) the avatar was accepted, and the cover's: what
    /// lets a profile image save that runs late leave alone an image a newer save has set
    /// (`pending::Work::SetProfileImages`). This identity's own bookkeeping, never published.
    #[serde(default, rename = "avatarAt", skip_serializing_if = "Option::is_none")]
    pub avatar_at: Option<String>,
    #[serde(default, rename = "coverAt", skip_serializing_if = "Option::is_none")]
    pub cover_at: Option<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

/// This identity's preferences that travel between its devices.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct PreferencesRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

/// An owned channel in the assembled settings: its record, with its id.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct OwnChannel {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(flatten)]
    pub record: OwnChannelRecord,
}

/// A watch in the assembled settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(flatten)]
    pub record: WatchRecord,
}

/// A followed channel in the assembled settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct FollowedChannel {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(flatten)]
    pub record: FollowChannelRecord,
}

/// A followed person in the assembled settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct FollowedPerson {
    pub did: String,
    pub at: String,
}

/// This identity's settings, assembled from their records. Each list is in key order.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub own_channels: Vec<OwnChannel>,
    pub watches: Vec<Watch>,
    pub followed_channels: Vec<FollowedChannel>,
    pub followed_people: Vec<FollowedPerson>,
    pub profile: Option<ProfileRecord>,
    pub preferences: PreferencesRecord,
    pub dismissed_invitations: Vec<DismissedInvitation>,
}

/// A dismissed invitation in the assembled settings.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct DismissedInvitation {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(flatten)]
    pub record: DismissedRecord,
}

/// Open one sealed settings record.
fn open<T: DeserializeOwned>(
    app_key: &[u8; 32],
    collection: &str,
    rkey: &str,
    sealed: &str,
) -> Result<T, String> {
    let json = pin_crypto::decrypt(&pin_derive::settings_key(app_key), sealed)
        .map_err(|e| format!("{collection}/{rkey}: {e}"))?;
    serde_json::from_slice(&json).map_err(|e| format!("{collection}/{rkey}: {e}"))
}

impl From<&Settings> for SettingsView {
    fn from(s: &Settings) -> Self {
        let mut profile = s
            .profile
            .as_ref()
            .map(|p| serde_json::to_value(p).expect("a profile serializes"));
        // Published as it always has been: readers tell a profile by its type.
        if let Some(serde_json::Value::Object(p)) = profile.as_mut() {
            p.remove("avatarAt");
            p.remove("coverAt");
            p.insert(
                "$type".into(),
                serde_json::Value::String("dev.sia.pin.profile".into()),
            );
        }
        SettingsView {
            subscriptions: s
                .watches
                .iter()
                .map(|w| crate::SubscriptionView {
                    channel_id: w.channel_id.clone(),
                    channel_key: w.record.channel_key.clone(),
                    did_dht: Some(w.record.author.clone()).filter(|a| !a.is_empty()),
                })
                .collect(),
            my_channels: s
                .own_channels
                .iter()
                .map(|c| crate::OwnedChannelView {
                    channel_id: c.channel_id.clone(),
                    channel_key: c.record.channel_key.clone(),
                    name: c.record.name.clone(),
                    visibility: Some(c.record.visibility.clone()),
                    show_on_profile: Some(c.record.show_on_profile),
                })
                .collect(),
            profile,
            follows: s
                .followed_channels
                .iter()
                .map(
                    |f| serde_json::json!({ "didDht": f.record.author, "channelID": f.channel_id }),
                )
                .collect(),
            handle_follows: s.followed_people.iter().map(|p| p.did.clone()).collect(),
        }
    }
}

/// One settings record as the doc holds it: where, and its sealed bytes.
#[derive(Deserialize, Debug, Clone)]
pub struct Entry {
    pub collection: String,
    pub rkey: String,
    /// The sealed value, as written.
    pub value: String,
}

/// This identity's settings, or `None` while the doc does not yet hold its state.
///
/// NOT LOADED IS NOT EMPTY. Until the restore has marked the doc, an empty read says
/// nothing about what this identity follows, so it is reported as `None` and every caller
/// treats it as unknown.
///
/// One scan of the doc for every collection, rather than one per collection: this is read
/// by most loops on most passes.
pub async fn read(
    doc: &Doc,
    blobs: &Store,
    _author_id: AuthorId,
    app_key: &[u8; 32],
) -> Result<Option<Settings>, String> {
    use n0_future::StreamExt as _;

    #[cfg(test)]
    crate::scans::count();

    let restored = pin_derive::collection_prefix(pin_derive::RESTORED_COLLECTION);
    let prefixes: Vec<(&str, String)> = pin_derive::SETTINGS_COLLECTIONS
        .iter()
        .map(|c| (*c, pin_derive::collection_prefix(c)))
        .collect();

    let stream = doc
        .get_many(iroh_docs::store::Query::all().build())
        .await
        .map_err(|e| format!("settings: {e}"))?;
    let mut stream = Box::pin(stream);
    let mut marked = false;
    let mut held: Vec<(&str, String, iroh_blobs::Hash)> = Vec::new();
    while let Some(entry) = stream.next().await {
        let entry = entry.map_err(|e| format!("settings: {e}"))?;
        let key = String::from_utf8_lossy(entry.key()).to_string();
        if key.starts_with(&restored) {
            marked = true;
            continue;
        }
        if let Some((collection, rkey)) = prefixes
            .iter()
            .find_map(|(c, p)| key.strip_prefix(p.as_str()).map(|r| (*c, r.to_string())))
        {
            held.push((collection, rkey, entry.content_hash()));
        }
    }
    if !marked {
        return Ok(None);
    }

    let mut entries = Vec::with_capacity(held.len());
    for (collection, rkey, hash) in held {
        let bytes = blobs
            .get_bytes(hash)
            .await
            .map_err(|e| format!("{collection}/{rkey}: {e}"))?;
        let value = String::from_utf8(bytes.to_vec())
            .map_err(|_| format!("{collection}/{rkey}: not UTF-8"))?;
        entries.push(Entry {
            collection: collection.to_string(),
            rkey,
            value,
        });
    }
    assemble(app_key, entries).map(Some)
}

/// Settings from their records, in whatever order the records come.
///
/// Pure, so the integration tier's fake doc assembles settings by this same rule. Each list
/// comes out in key order whatever order the records went in, so two readers of one set of
/// records give one answer. An entry that will not open FAILS rather than being skipped,
/// because a reader that acts on what is absent — the follow reconciler withdraws a follow
/// it does not find — would turn one unreadable record into a withdrawal. An entry in a
/// collection that is not settings is ignored.
pub fn assemble(app_key: &[u8; 32], entries: Vec<Entry>) -> Result<Settings, String> {
    let mut settings = Settings::default();
    for Entry {
        collection,
        rkey,
        value,
    } in entries
    {
        let c = collection.as_str();
        match c {
            pin_derive::OWN_CHANNEL_COLLECTION => settings.own_channels.push(OwnChannel {
                record: open(app_key, c, &rkey, &value)?,
                channel_id: rkey,
            }),
            pin_derive::WATCH_COLLECTION => settings.watches.push(Watch {
                record: open(app_key, c, &rkey, &value)?,
                channel_id: rkey,
            }),
            pin_derive::FOLLOW_CHANNEL_COLLECTION => {
                settings.followed_channels.push(FollowedChannel {
                    record: open(app_key, c, &rkey, &value)?,
                    channel_id: rkey,
                })
            }
            pin_derive::FOLLOW_PERSON_COLLECTION => {
                let made: AtRecord = open(app_key, c, &rkey, &value)?;
                settings.followed_people.push(FollowedPerson {
                    did: rkey,
                    at: made.at,
                })
            }
            pin_derive::DISMISSED_INVITATION_COLLECTION => {
                settings.dismissed_invitations.push(DismissedInvitation {
                    record: open(app_key, c, &rkey, &value)?,
                    channel_id: rkey,
                })
            }
            pin_derive::PROFILE_COLLECTION => {
                settings.profile = Some(open(app_key, c, &rkey, &value)?)
            }
            pin_derive::PREFERENCES_COLLECTION => {
                settings.preferences = open(app_key, c, &rkey, &value)?
            }
            _ => {}
        }
    }
    settings
        .own_channels
        .sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    settings
        .watches
        .sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    settings
        .followed_channels
        .sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    settings.followed_people.sort_by(|a, b| a.did.cmp(&b.did));
    settings
        .dismissed_invitations
        .sort_by(|a, b| a.channel_id.cmp(&b.channel_id));
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};
    use crate::{write_record, GestureContext};

    /// Seal `value` and write it as `collection/rkey`, as the commands will.
    async fn put<T: Serialize>(
        doc: &Doc,
        author_id: AuthorId,
        app_key: &[u8; 32],
        collection: &str,
        rkey: &str,
        value: &T,
    ) -> Result<(), String> {
        let json = serde_json::to_vec(value).map_err(|e| format!("{collection}: {e}"))?;
        let sealed = pin_crypto::encrypt(&pin_derive::settings_key(app_key), &json)?;
        write_record(doc, author_id, collection, rkey, sealed.into_bytes()).await
    }

    /// Mark the doc restored, as the restore will: through the API.
    async fn restore(me: &Identity) {
        let ctx = GestureContext {
            doc: me.doc.clone(),
            blobs: me.blobs.clone(),
            author_id: me.author_id,
            app_key: me.app_key,
            asks: crate::Asks::default(),
        };
        let answer =
            crate::api::call(&ctx, r#"{"id":"r","command":{"verb":"mark-restored"}}"#, AT).await;
        assert!(!answer.contains("error"), "{answer}");
    }

    const AT: &str = "2026-11-17T00:00:00.000Z";
    const CHAN_A: &str = "aaaaaaaaaaaaaaaa";
    const CHAN_B: &str = "bbbbbbbbbbbbbbbb";
    const PERSON: &str = "did:dht:person";

    async fn entries(me: &Identity) -> Result<Option<Settings>, String> {
        read(&me.doc, &me.blobs, me.author_id, &me.app_key).await
    }

    /// One of everything, written as the commands will write them.
    async fn seed(me: &Identity) {
        let put_at = |c: &'static str, r: &'static str, v: serde_json::Value| async move {
            put(&me.doc, me.author_id, &me.app_key, c, r, &v)
                .await
                .expect("put")
        };
        put(
            &me.doc,
            me.author_id,
            &me.app_key,
            pin_derive::OWN_CHANNEL_COLLECTION,
            CHAN_A,
            &OwnChannelRecord {
                channel_key: "KA".into(),
                name: "Mine".into(),
                created_at: AT.into(),
                visibility: "public".into(),
                show_on_profile: false,
            },
        )
        .await
        .expect("own");
        // Written in reverse key order, to see the read put them in order.
        for ch in [CHAN_B, CHAN_A] {
            put_at(
                pin_derive::WATCH_COLLECTION,
                ch,
                serde_json::json!({"channelKey": format!("K{ch}"), "author": PERSON, "at": AT}),
            )
            .await;
        }
        put_at(
            pin_derive::FOLLOW_CHANNEL_COLLECTION,
            CHAN_B,
            serde_json::json!({"author": PERSON, "at": AT}),
        )
        .await;
        put_at(
            pin_derive::FOLLOW_PERSON_COLLECTION,
            PERSON,
            serde_json::json!({"at": AT}),
        )
        .await;
        put_at(
            pin_derive::DISMISSED_INVITATION_COLLECTION,
            CHAN_B,
            serde_json::json!({"seatID": "seat-1", "at": AT}),
        )
        .await;
        put_at(
            pin_derive::PROFILE_COLLECTION,
            pin_derive::SELF_RKEY,
            serde_json::json!({"username": "me", "avatarURL": "sia://a", "updatedAt": AT}),
        )
        .await;
        put_at(
            pin_derive::PREFERENCES_COLLECTION,
            pin_derive::SELF_RKEY,
            serde_json::json!({"theme": "corners"}),
        )
        .await;
    }

    #[tokio::test]
    async fn settings_read_as_not_loaded_until_the_doc_is_marked_restored() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        assert_eq!(entries(&me).await.expect("read"), None, "an empty doc");
        seed(&me).await;
        assert_eq!(
            entries(&me).await.expect("read"),
            None,
            "entries are not settings until the doc says it holds this identity's state"
        );
        restore(&me).await;
        assert!(entries(&me).await.expect("read").is_some());
    }

    #[tokio::test]
    async fn settings_assemble_from_their_entries_in_one_scan() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        seed(&me).await;
        restore(&me).await;

        crate::scans::reset();
        let got = entries(&me).await.expect("read").expect("loaded");
        assert_eq!(crate::scans::taken(), 1, "one scan for every collection");

        assert_eq!(got.own_channels.len(), 1);
        assert_eq!(got.own_channels[0].channel_id, CHAN_A);
        assert!(!got.own_channels[0].record.show_on_profile);
        assert_eq!(
            got.watches
                .iter()
                .map(|w| (w.channel_id.as_str(), w.record.channel_key.as_str()))
                .collect::<Vec<_>>(),
            vec![(CHAN_A, "Kaaaaaaaaaaaaaaaa"), (CHAN_B, "Kbbbbbbbbbbbbbbbb")],
            "in key order whatever order they were written in"
        );
        assert_eq!(got.followed_channels[0].channel_id, CHAN_B);
        assert_eq!(got.followed_channels[0].record.author, PERSON);
        assert_eq!(got.followed_people[0].did, PERSON);
        assert_eq!(got.dismissed_invitations[0].channel_id, CHAN_B);
        assert_eq!(got.dismissed_invitations[0].record.seat_id, "seat-1");
        let profile = got.profile.as_ref().expect("profile");
        assert_eq!(profile.username.as_deref(), Some("me"));
        assert_eq!(profile.avatar_url.as_deref(), Some("sia://a"));
        assert_eq!(got.preferences.theme.as_deref(), Some("corners"));
    }

    #[tokio::test]
    async fn a_removed_entry_is_gone_from_the_read() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        seed(&me).await;
        restore(&me).await;
        crate::delete_record(&me.doc, me.author_id, pin_derive::WATCH_COLLECTION, CHAN_B)
            .await
            .expect("delete");
        let got = entries(&me).await.expect("read").expect("loaded");
        assert_eq!(got.watches.len(), 1);
        assert_eq!(got.watches[0].channel_id, CHAN_A);
    }

    #[tokio::test]
    async fn an_entry_that_will_not_open_fails_the_read() {
        // Skipping it would read as the entry being absent, and the follow reconciler
        // withdraws a follow it does not find.
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        seed(&me).await;
        restore(&me).await;
        write_record(
            &me.doc,
            me.author_id,
            pin_derive::FOLLOW_CHANNEL_COLLECTION,
            CHAN_A,
            b"not sealed".to_vec(),
        )
        .await
        .expect("write");
        assert!(entries(&me).await.is_err());
    }

    #[test]
    fn assembly_puts_every_list_in_key_order_whatever_order_the_records_come_in() {
        // The doc hands records over in key order; a fake, or any other caller, may not.
        let app_key = [7u8; 32];
        let seal = |v: serde_json::Value| {
            pin_crypto::encrypt(
                &pin_derive::settings_key(&app_key),
                &serde_json::to_vec(&v).unwrap(),
            )
            .unwrap()
        };
        let entry = |c: &str, r: &str, v: serde_json::Value| Entry {
            collection: c.into(),
            rkey: r.into(),
            value: seal(v),
        };
        let at = serde_json::json!({"at": AT});
        let watch = serde_json::json!({"channelKey": "K", "author": PERSON, "at": AT});
        let follow = serde_json::json!({"author": PERSON, "at": AT});
        let own = serde_json::json!({
            "channelKey": "K", "name": "n", "createdAt": AT,
            "visibility": "public", "showOnProfile": true
        });
        let mut entries = Vec::new();
        for r in [CHAN_B, CHAN_A] {
            entries.push(entry(pin_derive::OWN_CHANNEL_COLLECTION, r, own.clone()));
            entries.push(entry(pin_derive::WATCH_COLLECTION, r, watch.clone()));
            entries.push(entry(
                pin_derive::FOLLOW_CHANNEL_COLLECTION,
                r,
                follow.clone(),
            ));
            entries.push(entry(
                pin_derive::DISMISSED_INVITATION_COLLECTION,
                r,
                serde_json::json!({"seatID": "s", "at": AT}),
            ));
        }
        for d in ["did:dht:z", "did:dht:a"] {
            entries.push(entry(pin_derive::FOLLOW_PERSON_COLLECTION, d, at.clone()));
        }
        let got = assemble(&app_key, entries).expect("assemble");
        let ab = vec![CHAN_A.to_string(), CHAN_B.to_string()];
        let ids = |v: Vec<&String>| v.into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(
            ids(got.own_channels.iter().map(|c| &c.channel_id).collect()),
            ab
        );
        assert_eq!(ids(got.watches.iter().map(|c| &c.channel_id).collect()), ab);
        assert_eq!(
            ids(got
                .followed_channels
                .iter()
                .map(|c| &c.channel_id)
                .collect()),
            ab
        );
        assert_eq!(
            ids(got
                .dismissed_invitations
                .iter()
                .map(|d| &d.channel_id)
                .collect()),
            ab
        );
        assert_eq!(
            ids(got.followed_people.iter().map(|p| &p.did).collect()),
            vec!["did:dht:a".to_string(), "did:dht:z".to_string()]
        );
    }

    #[test]
    fn assembled_settings_carry_exactly_these_keys() {
        // What crosses to the frontend: a field name is as load-bearing as its value.
        let settings = Settings {
            own_channels: vec![OwnChannel {
                channel_id: CHAN_A.into(),
                record: OwnChannelRecord {
                    channel_key: "K".into(),
                    name: "n".into(),
                    created_at: AT.into(),
                    visibility: "public".into(),
                    show_on_profile: true,
                },
            }],
            watches: vec![Watch {
                channel_id: CHAN_A.into(),
                record: WatchRecord {
                    channel_key: "K".into(),
                    author: PERSON.into(),
                    at: AT.into(),
                },
            }],
            followed_channels: vec![FollowedChannel {
                channel_id: CHAN_A.into(),
                record: FollowChannelRecord {
                    author: PERSON.into(),
                    at: AT.into(),
                },
            }],
            followed_people: vec![FollowedPerson {
                did: PERSON.into(),
                at: AT.into(),
            }],
            profile: Some(ProfileRecord {
                username: Some("u".into()),
                display_name: Some("d".into()),
                bio: Some("b".into()),
                avatar_url: Some("a".into()),
                cover_url: Some("c".into()),
                avatar_at: Some(AT.into()),
                cover_at: Some(AT.into()),
                updated_at: AT.into(),
            }),
            preferences: PreferencesRecord {
                theme: Some("rounded".into()),
            },
            dismissed_invitations: vec![DismissedInvitation {
                channel_id: CHAN_A.into(),
                record: DismissedRecord {
                    seat_id: "s".into(),
                    at: AT.into(),
                },
            }],
        };
        let json = serde_json::to_value(&settings).expect("serialize");
        let keys = |v: &serde_json::Value| -> Vec<String> {
            let mut k: Vec<String> = v.as_object().expect("object").keys().cloned().collect();
            k.sort();
            k
        };
        assert_eq!(
            keys(&json),
            [
                "dismissedInvitations",
                "followedChannels",
                "followedPeople",
                "ownChannels",
                "preferences",
                "profile",
                "watches"
            ]
        );
        assert_eq!(
            keys(&json["ownChannels"][0]),
            [
                "channelID",
                "channelKey",
                "createdAt",
                "name",
                "showOnProfile",
                "visibility"
            ]
        );
        assert_eq!(
            keys(&json["watches"][0]),
            ["at", "author", "channelID", "channelKey"]
        );
        assert_eq!(
            keys(&json["followedChannels"][0]),
            ["at", "author", "channelID"]
        );
        assert_eq!(keys(&json["followedPeople"][0]), ["at", "did"]);
        assert_eq!(
            keys(&json["dismissedInvitations"][0]),
            ["at", "channelID", "seatID"]
        );
        assert_eq!(
            keys(&json["profile"]),
            [
                "avatarAt",
                "avatarURL",
                "bio",
                "coverAt",
                "coverURL",
                "displayName",
                "updatedAt",
                "username"
            ]
        );
        assert_eq!(keys(&json["preferences"]), ["theme"]);

        // What is PUBLISHED, in the directory: the save stamps are this identity's own.
        let view = crate::SettingsView::from(&settings);
        assert_eq!(
            keys(view.profile.as_ref().expect("a profile")),
            [
                "$type",
                "avatarURL",
                "bio",
                "coverURL",
                "displayName",
                "updatedAt",
                "username"
            ]
        );
    }
}
