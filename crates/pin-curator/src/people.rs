//! Who the mention picker offers: everyone this identity's Curator holds a directory for.
//!
//! Read from the crawl's own index rather than walked from the network, so the list is as
//! current as the index — somebody followed a moment ago is offered as soon as the
//! engagement pass has read them, which the settings command asks for at once — and costs
//! one doc read per held identity rather than a resolve each.
//!
//! RANKED, NEVER NARROWED (John, 2026-10-18: everyone). In bands: the people in the
//! context the box is writing into (a post's author and whoever has spoken under it), then
//! the people this identity follows, by person or by channel, then the people they follow,
//! then everyone else; by name within a band. The distance is the crawl's own, from the
//! same breadth-first walk over held edges that orders what it reads.

use std::collections::{BTreeMap, BTreeSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};

use crate::discover::{distances, edges_of, read_directory, DirectoryRecord, UNREACHED};

/// One person the picker can offer. Field names are the frontend's `ReachablePerson`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MentionCandidate {
    pub did: String,
    /// Their @-name, or a short did for somebody who chose none, so nobody is dropped for
    /// lacking one.
    pub handle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(rename = "avatarURL", skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    /// Hops from this identity's own graph: 0 for somebody it follows. Absent when the graph
    /// does not reach them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<u32>,
}

/// A did:dht shortened for display, as the frontend's `shortDid` spells it.
fn short_did(did: &str) -> String {
    let key = did.strip_prefix("did:dht:").unwrap_or(did);
    let tail = &key[key.len().saturating_sub(6)..];
    format!("did:dht:…{tail}")
}

/// Everyone held, ranked for a picker writing into `context` — the dids a box is most
/// likely to mention, in any order.
pub async fn mention_candidates(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    app_key: &[u8; 32],
    context: &[String],
) -> Result<Vec<MentionCandidate>, String> {
    let settings = crate::read_settings(doc, blobs, author_id, app_key).await?;
    let follows = crate::engagement::graph_actors(&settings);
    let own = crate::own_did(app_key);
    let mut held = BTreeMap::new();
    for did in crate::list_rkeys(doc, author_id, pin_derive::DIRECTORY_COLLECTION).await? {
        if let Some(record) = read_directory(doc, blobs, author_id, &did).await {
            held.insert(did, record);
        }
    }
    Ok(rank(&held, &follows, context, &own))
}

/// The ranking, apart from any doc.
pub(crate) fn rank(
    held: &BTreeMap<String, DirectoryRecord>,
    follows: &BTreeSet<String>,
    context: &[String],
    own: &str,
) -> Vec<MentionCandidate> {
    let edges: BTreeMap<String, Vec<String>> = held
        .iter()
        .map(|(did, record)| (did.clone(), edges_of(record)))
        .collect();
    let dist = distances(follows, &edges);
    let context: BTreeSet<&str> = context.iter().map(String::as_str).collect();

    let mut people: Vec<MentionCandidate> = held
        .iter()
        .filter(|(did, _)| did.as_str() != own)
        .map(|(did, record)| {
            let field = |name: &str| {
                record
                    .profile
                    .as_ref()
                    .and_then(|p| p.get(name))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let username = field("username");
            MentionCandidate {
                did: did.clone(),
                handle: username.clone().unwrap_or_else(|| short_did(did)),
                username,
                avatar_url: field("avatarURL"),
                distance: dist.get(did).copied().filter(|d| *d != UNREACHED),
            }
        })
        .collect();
    // Somebody in the context the crawl has not read is still the likeliest mention there.
    for did in &context {
        if *did != own && !held.contains_key(*did) {
            people.push(MentionCandidate {
                did: did.to_string(),
                handle: short_did(did),
                username: None,
                avatar_url: None,
                distance: None,
            });
        }
    }

    let band = |p: &MentionCandidate| {
        if context.contains(p.did.as_str()) {
            0
        } else {
            match p.distance {
                Some(0) => 1,
                Some(1) => 2,
                _ => 3,
            }
        }
    };
    people.sort_by_cached_key(|p| (band(p), p.handle.to_lowercase(), p.did.clone()));
    people
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(username: Option<&str>, follows: &[&str]) -> DirectoryRecord {
        serde_json::from_value(serde_json::json!({
            "profile": username.map(|u| serde_json::json!({ "username": u, "avatarURL": format!("sia://{u}") })),
            "handleFollows": follows,
        }))
        .unwrap()
    }

    fn held(people: &[(&str, Option<&str>, &[&str])]) -> BTreeMap<String, DirectoryRecord> {
        people
            .iter()
            .map(|(did, name, follows)| (did.to_string(), record(*name, follows)))
            .collect()
    }

    fn order(ranked: &[MentionCandidate]) -> Vec<&str> {
        ranked.iter().map(|p| p.did.as_str()).collect()
    }

    #[test]
    fn everyone_held_is_offered_nearest_band_first_and_by_name_within_one() {
        let held = held(&[
            ("did:dht:zed", Some("zed"), &["did:dht:bea"]),
            ("did:dht:amy", Some("amy"), &[]),
            ("did:dht:bea", Some("bea"), &["did:dht:cal"]),
            ("did:dht:cal", Some("cal"), &[]),
            ("did:dht:dee", Some("dee"), &[]),
            ("did:dht:abe", Some("abe"), &[]),
        ]);
        let follows: BTreeSet<String> = ["did:dht:zed", "did:dht:amy"]
            .into_iter()
            .map(String::from)
            .collect();
        let ranked = rank(&held, &follows, &[], "did:dht:me");
        assert_eq!(
            order(&ranked),
            vec![
                // Followed, by name.
                "did:dht:amy",
                "did:dht:zed",
                // Followed by somebody followed.
                "did:dht:bea",
                // Everyone else, by name — two hops and unreached alike.
                "did:dht:abe",
                "did:dht:cal",
                "did:dht:dee",
            ]
        );
        assert_eq!(ranked[0].distance, Some(0));
        assert_eq!(ranked[2].distance, Some(1));
        assert_eq!(ranked[3].distance, None, "nobody followed reaches abe");
    }

    #[test]
    fn the_context_comes_first_held_or_not_and_this_identity_never() {
        let held = held(&[
            ("did:dht:amy", Some("amy"), &[]),
            ("did:dht:zed", Some("zed"), &[]),
            ("did:dht:me", Some("me"), &[]),
        ]);
        let follows: BTreeSet<String> = ["did:dht:amy".to_string()].into();
        let context = vec![
            "did:dht:zed".to_string(),
            "did:dht:new".to_string(),
            "did:dht:me".to_string(),
        ];
        let ranked = rank(&held, &follows, &context, "did:dht:me");
        assert_eq!(
            order(&ranked),
            vec!["did:dht:new", "did:dht:zed", "did:dht:amy"],
            "the context's people ahead of a follow, by name; never this identity"
        );
        assert_eq!(ranked[0].handle, "did:dht:…new");
    }

    #[test]
    fn somebody_with_no_name_is_offered_under_a_short_did() {
        let held = held(&[("did:dht:abcdefghijk", None, &[])]);
        let ranked = rank(&held, &BTreeSet::new(), &[], "did:dht:me");
        assert_eq!(ranked[0].handle, "did:dht:…fghijk");
        assert_eq!(ranked[0].username, None);
    }

    #[test]
    fn a_candidate_speaks_the_frontends_field_names() {
        let held = held(&[("did:dht:amy", Some("amy"), &[])]);
        let follows: BTreeSet<String> = ["did:dht:amy".to_string()].into();
        let value = serde_json::to_value(&rank(&held, &follows, &[], "did:dht:me")[0]).unwrap();
        let keys: BTreeSet<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["avatarURL", "did", "distance", "handle", "username"].into()
        );
    }
}
