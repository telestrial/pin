//! Signed packets this identity holds for other people's pointers, and putting them back on
//! the DHT when a read finds the key absent.
//!
//! A pointer lives on Mainline only while some instance of its owner re-signs it, and is
//! forgotten about two hours after the last signature. So a channel whose author has been
//! offline that long has a pointer nobody can find, while every object behind it is still
//! on Sia — readable by anybody who already holds a URL for it (`crate::ladder`), and by
//! nobody arriving with only a link.
//!
//! Anybody who has read the pointer holds what fixes that: the author's signed packet. It
//! needs no key to publish, since the signature in it is the author's, and it keeps the
//! author's own timestamp, so putting it back can only fill a gap: Mainline and the relays
//! refuse a packet older than one they hold, and every reader takes the newest. A packet
//! RE-SIGNED by somebody holding the seed would do the opposite and bury a newer pointer
//! (`crate::keepalive`'s doc), which is why only the bytes the author signed are put back.
//!
//! Three parts, each in the one place it belongs:
//!
//! - [`hold`]: every pointer read takes `crate::peer::read_owned`, and a packet that read
//!   found is kept at `held-packet/<key>` — written only when what the packet SAYS moves, so
//!   an author's re-sign every half hour writes nothing. The deleted marker drops it.
//! - [`release_channel`]: a channel judged gone (`crate::gone`) has its packets removed
//!   where the verdict is written, so nothing judged gone is ever put back.
//! - [`note_absent`] and [`run_reput_lane`]: a read that finds a key absent while a packet is
//!   held for it asks the lane, which puts it back beside the keep-alive passes — never
//!   inside the read, so no screen waits on a publish. An identity's own packet is held by
//!   the crawl's record of them (`DirectoryRecord.packet`), and put back the same way.
//!
//! Network-wide this costs about one publish per key per expiry: once somebody has put a
//! packet back, every other holder's next read finds it and asks nothing.

use std::collections::{BTreeMap, BTreeSet};

use iroh_blobs::api::Store;
use iroh_docs::{api::Doc, AuthorId};

use crate::{delete_record, read_record, write_record};

const COLLECTION: &str = pin_derive::HELD_PACKET_COLLECTION;

/// Keep the packet a read just found under `key`, unless what it says is already held.
///
/// The packet is the newest this process has seen under the key (`pin_pkarr::seen_packet`),
/// which the read that found it put there. Written only when its records differ from the
/// held packet's and it is newer: a re-sign moves the timestamp alone, and any packet naming
/// the current URL puts back as well as another. The deleted marker removes the held packet
/// instead, so a deleted channel is never put back.
pub(crate) async fn hold(doc: &Doc, blobs: &Store, author_id: AuthorId, key: &str) {
    let Some(seen) = pin_pkarr::seen_packet(key) else {
        return;
    };
    let Ok((records, signed_at)) = pin_pkarr::verify_relay_payload(key, &seen) else {
        return;
    };
    let held = read_record(doc, blobs, author_id, COLLECTION, key)
        .await
        .ok()
        .flatten();
    if pin_channel::manifest_url_in(&records).as_deref() == Some(pin_channel::DELETED_POINTER) {
        if held.is_some() {
            let _ = delete_record(doc, author_id, COLLECTION, key).await;
        }
        return;
    }
    if let Some(held) = held.and_then(|h| pin_pkarr::verify_relay_payload(key, &h).ok()) {
        if held.0 == records || held.1 >= signed_at {
            return;
        }
    }
    if let Err(e) = write_record(doc, author_id, COLLECTION, key, seen).await {
        log::warn!("curator held: could not keep {}: {e}", short(key));
    }
}

/// Remove the packets held for a channel's pointers — its manifest, tallies, conversations
/// and member tree — because it was judged gone. Read before each delete, so a channel with
/// nothing held writes nothing.
pub(crate) async fn release_channel(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    channel_key: &[u8; 32],
) {
    let keys = [
        pin_channel::manifest_locator_key(channel_key),
        pin_channel::tallies_locator_key(channel_key),
        pin_channel::conversations_locator_key(channel_key),
        pin_channel::members_locator_key(channel_key),
    ];
    for key in keys.into_iter().flatten() {
        if let Ok(Some(_)) = read_record(doc, blobs, author_id, COLLECTION, &key).await {
            let _ = delete_record(doc, author_id, COLLECTION, &key).await;
        }
    }
}

/// The packet held to put back under `key`: a channel pointer's from `held-packet/`, else an
/// identity's own from the crawl's record of them.
pub(crate) async fn held_payload(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    key: &str,
) -> Option<Vec<u8>> {
    if let Ok(Some(payload)) = read_record(doc, blobs, author_id, COLLECTION, key).await {
        return Some(payload);
    }
    let did = if key.starts_with("did:dht:") {
        key.to_string()
    } else {
        format!("did:dht:{key}")
    };
    crate::discover::read_directory(doc, blobs, author_id, &did)
        .await
        .and_then(|record| record.packet)
        .and_then(|b64| pin_crypto::b64_decode(&b64))
}

/// A read found `key` absent: ask the lane to put back what is held for it, if anything is.
pub(crate) async fn note_absent(doc: &Doc, blobs: &Store, author_id: AuthorId, key: &str) {
    if held_payload(doc, blobs, author_id, key).await.is_none() {
        return;
    }
    if let Ok(mut pending) = PENDING.lock() {
        pending.insert(key.to_string());
    }
    let _ = wake().0.try_send(());
}

/// Keys read absent with a packet held, waiting for the lane.
static PENDING: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

/// What wakes the lane. One slot: a wake already waiting covers every key added since.
fn wake() -> &'static (async_channel::Sender<()>, async_channel::Receiver<()>) {
    static WAKE: std::sync::OnceLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
        std::sync::OnceLock::new();
    WAKE.get_or_init(|| async_channel::bounded(1))
}

fn take_pending() -> Vec<String> {
    PENDING
        .lock()
        .map(|mut p| std::mem::take(&mut *p).into_iter().collect())
        .unwrap_or_default()
}

/// How long a key put back, or found superseded, is left before it is put back again.
///
/// Protects the network from one key put again by every read that finds it absent before
/// the first put has spread — the pull loop and the queue can both read it in one pass.
/// Half an hour is the cadence an author's own keep-alive re-signs at, so a holder keeps a
/// key alive no harder than its owner would. Provisional; nothing measured it.
const REPUT_AGAIN: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// What putting one key back came to, for a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reput {
    Put,
    Superseded,
    /// Put back within [`REPUT_AGAIN`] already.
    Recent,
    /// Nothing held for it any more: released since the read asked.
    NotHeld,
    Failed(String),
}

/// Put back what is held for each of `keys`, through `put`, skipping a key put back or found
/// superseded within [`REPUT_AGAIN`] by `last`. A failed put is not remembered, so the next
/// read that finds the key absent asks again.
pub(crate) async fn reput<F, Fut>(
    doc: &Doc,
    blobs: &Store,
    author_id: AuthorId,
    keys: Vec<String>,
    last: &mut BTreeMap<String, n0_future::time::Instant>,
    put: F,
) -> Vec<(String, Reput)>
where
    F: Fn(String, Vec<u8>) -> Fut,
    Fut: std::future::Future<Output = Result<pin_pkarr::Republished, String>>,
{
    let now = n0_future::time::Instant::now();
    last.retain(|_, at| now.duration_since(*at) < REPUT_AGAIN);
    let mut done = Vec::new();
    for key in keys {
        if last.contains_key(&key) {
            done.push((key, Reput::Recent));
            continue;
        }
        let Some(payload) = held_payload(doc, blobs, author_id, &key).await else {
            done.push((key, Reput::NotHeld));
            continue;
        };
        let outcome = match put(key.clone(), payload).await {
            Ok(pin_pkarr::Republished::Put) => Reput::Put,
            Ok(pin_pkarr::Republished::Superseded) => Reput::Superseded,
            Err(e) => Reput::Failed(e),
        };
        if matches!(outcome, Reput::Put | Reput::Superseded) {
            last.insert(key.clone(), now);
        }
        done.push((key, outcome));
    }
    done
}

/// Put held packets back as reads find their keys absent — forever. Raced beside the
/// keep-alive passes in the same task, never spawned.
pub(crate) async fn run_reput_lane(doc: Doc, blobs: Store, author_id: AuthorId) -> ! {
    let mut last = BTreeMap::new();
    loop {
        if wake().1.recv().await.is_err() {
            std::future::pending::<()>().await;
        }
        let keys = take_pending();
        if keys.is_empty() {
            continue;
        }
        let done = reput(
            &doc,
            &blobs,
            author_id,
            keys,
            &mut last,
            |key, payload| async move { pin_pkarr::republish(&key, &payload).await },
        )
        .await;
        for (key, outcome) in done {
            match outcome {
                Reput::Put => log::info!("curator held: put back {}", short(&key)),
                Reput::Superseded => {
                    log::debug!(
                        "curator held: {} superseded, newer is published",
                        short(&key)
                    )
                }
                Reput::Failed(e) => log::warn!("curator held: put back {}: {e}", short(&key)),
                Reput::Recent | Reput::NotHeld => {}
            }
        }
    }
}

fn short(key: &str) -> String {
    key.chars().take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{Identity, World};

    fn signed(seed: u8, url: &str) -> (String, Vec<u8>) {
        let packet =
            pin_pkarr::build_packet(&[seed; 32], &pin_channel::manifest_records(url)).unwrap();
        pin_pkarr::remember_seen(&packet);
        (
            pin_pkarr::public_key_from_seed(&[seed; 32]).unwrap(),
            packet.to_relay_payload().to_vec(),
        )
    }

    async fn held(id: &Identity, key: &str) -> Option<Vec<u8>> {
        read_record(&id.doc, &id.blobs, id.author_id, COLLECTION, key)
            .await
            .unwrap()
    }

    /// A packet read is kept; a re-sign naming the same URL writes nothing; a packet naming a
    /// new URL replaces it; the deleted marker removes it.
    #[tokio::test]
    async fn a_read_packet_is_kept_until_what_it_says_moves_and_the_marker_drops_it() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (key, first) = signed(41, "sia://one");
        hold(&john.doc, &john.blobs, john.author_id, &key).await;
        assert_eq!(held(&john, &key).await, Some(first.clone()));

        // A later signature over the same records: the author's keep-alive.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let (_, resigned) = signed(41, "sia://one");
        assert_ne!(resigned, first);
        hold(&john.doc, &john.blobs, john.author_id, &key).await;
        assert_eq!(
            held(&john, &key).await,
            Some(first),
            "a re-sign is not kept"
        );

        std::thread::sleep(std::time::Duration::from_millis(2));
        let (_, moved) = signed(41, "sia://two");
        hold(&john.doc, &john.blobs, john.author_id, &key).await;
        assert_eq!(held(&john, &key).await, Some(moved));

        std::thread::sleep(std::time::Duration::from_millis(2));
        signed(41, pin_channel::DELETED_POINTER);
        hold(&john.doc, &john.blobs, john.author_id, &key).await;
        assert_eq!(held(&john, &key).await, None, "the marker drops it");
    }

    /// A packet this process saw is not kept over a newer one already held — one another of
    /// this identity's devices read and synced in.
    #[tokio::test]
    async fn an_older_packet_seen_here_does_not_replace_a_newer_one_held() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (key, _older) = signed(47, "sia://one");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let newer =
            pin_pkarr::build_packet(&[47u8; 32], &pin_channel::manifest_records("sia://two"))
                .unwrap()
                .to_relay_payload()
                .to_vec();
        write_record(&john.doc, john.author_id, COLLECTION, &key, newer.clone())
            .await
            .unwrap();
        hold(&john.doc, &john.blobs, john.author_id, &key).await;
        assert_eq!(held(&john, &key).await, Some(newer));
    }

    /// AGAINST LIVE MAINLINE: a packet held for a key the DHT reads absent is put back by the
    /// real route, the real lane and the real publish, and found afterwards byte for byte.
    ///
    /// A key nobody ever published stands in for one whose author went quiet: the DHT cannot
    /// tell the two apart, both read Absent, so no two-hour wait is needed. A random seed
    /// each run, since a seed of repeated bytes is already published under by somebody.
    /// Run on demand: `cargo test -p pin-curator live_ -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn live_a_held_packet_read_absent_is_put_back_on_mainline() {
        use std::hash::{BuildHasher, Hasher};
        let seed: [u8; 32] = std::array::from_fn(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.finish() as u8
        });
        let packet =
            pin_pkarr::build_packet(&seed, &pin_channel::manifest_records("sia://held-live"))
                .unwrap();
        let key = pin_pkarr::public_key_from_seed(&seed).unwrap();
        let payload = packet.to_relay_payload().to_vec();

        let world = World::new();
        let john = Identity::new(&world, 1).await;
        write_record(&john.doc, john.author_id, COLLECTION, &key, payload.clone())
            .await
            .unwrap();
        let before = pin_pkarr::lookup(&key).await.unwrap();
        println!("before: {before:?}");
        assert!(matches!(before, pin_pkarr::Lookup::Absent), "{before:?}");

        let lane = run_reput_lane(john.doc.clone(), john.blobs.clone(), john.author_id);
        let drive = async {
            let started = std::time::Instant::now();
            let read = crate::peer::read_owned(
                None,
                Some((&john.doc, &john.blobs, john.author_id)),
                &key,
                "did:dht:nobody",
            )
            .await
            .expect("somebody answered");
            assert!(read.0.is_empty(), "the read finds the key absent");
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if let pin_pkarr::Lookup::Found(records) = pin_pkarr::lookup(&key).await.unwrap() {
                    println!("found after {:?}: {records:?}", started.elapsed());
                    return true;
                }
            }
            false
        };
        let found = tokio::select! {
            _ = lane => unreachable!("the lane never returns"),
            found = drive => found,
        };
        assert!(found, "the held packet was put back");
        let seen = pin_pkarr::seen_packet(&key).expect("the lookup saw it");
        assert_eq!(seen, payload, "put back byte for byte, its own timestamp");
    }

    /// A channel judged gone has every pointer's packet removed.
    #[tokio::test]
    async fn a_channel_released_keeps_no_packet_for_any_pointer() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let k = [42u8; 32];
        let keys = [
            pin_channel::manifest_locator_key(&k).unwrap(),
            pin_channel::tallies_locator_key(&k).unwrap(),
            pin_channel::conversations_locator_key(&k).unwrap(),
            pin_channel::members_locator_key(&k).unwrap(),
        ];
        for key in &keys {
            write_record(&john.doc, john.author_id, COLLECTION, key, b"p".to_vec())
                .await
                .unwrap();
        }
        let other = pin_pkarr::public_key_from_seed(&[43u8; 32]).unwrap();
        write_record(&john.doc, john.author_id, COLLECTION, &other, b"p".to_vec())
            .await
            .unwrap();

        release_channel(&john.doc, &john.blobs, john.author_id, &k).await;
        for key in &keys {
            assert_eq!(held(&john, key).await, None);
        }
        assert!(
            held(&john, &other).await.is_some(),
            "another channel's stays"
        );
    }

    /// The lane puts back exactly what is held, once per window; a key nothing is held for is
    /// not put; a failure is asked again; an identity's packet comes from the crawl's record.
    #[tokio::test]
    async fn held_packets_are_put_back_once_per_window_and_a_failure_is_retried() {
        let world = World::new();
        let john = Identity::new(&world, 1).await;
        let (key, payload) = signed(44, "sia://held");
        write_record(&john.doc, john.author_id, COLLECTION, &key, payload.clone())
            .await
            .unwrap();
        let nothing = pin_pkarr::public_key_from_seed(&[45u8; 32]).unwrap();

        let puts = std::sync::Mutex::new(Vec::new());
        let fail = std::sync::atomic::AtomicBool::new(true);
        let put = |k: String, p: Vec<u8>| {
            puts.lock().unwrap().push((k, p));
            let failed = fail.load(std::sync::atomic::Ordering::SeqCst);
            async move {
                if failed {
                    Err("nobody answered".to_string())
                } else {
                    Ok(pin_pkarr::Republished::Put)
                }
            }
        };
        let mut last = BTreeMap::new();

        let done = reput(
            &john.doc,
            &john.blobs,
            john.author_id,
            vec![key.clone(), nothing.clone()],
            &mut last,
            &put,
        )
        .await;
        assert!(matches!(done[0].1, Reput::Failed(_)));
        assert_eq!(done[1].1, Reput::NotHeld);
        assert_eq!(
            puts.lock().unwrap().as_slice(),
            &[(key.clone(), payload.clone())]
        );

        fail.store(false, std::sync::atomic::Ordering::SeqCst);
        let done = reput(
            &john.doc,
            &john.blobs,
            john.author_id,
            vec![key.clone()],
            &mut last,
            &put,
        )
        .await;
        assert_eq!(done[0].1, Reput::Put, "a failure is asked again");
        let done = reput(
            &john.doc,
            &john.blobs,
            john.author_id,
            vec![key.clone()],
            &mut last,
            &put,
        )
        .await;
        assert_eq!(done[0].1, Reput::Recent);
        assert_eq!(puts.lock().unwrap().len(), 2);

        // An identity: no held-packet record, its packet in the crawl's record of them.
        let person = pin_pkarr::build_packet(&[46u8; 32], &[]).unwrap();
        let did = format!("did:dht:{}", person.public_key().to_z32());
        john.hold_at(&did, serde_json::json!({}), "2026-11-14T00:00:00Z")
            .await;
        let mut record =
            crate::discover::read_directory(&john.doc, &john.blobs, john.author_id, &did)
                .await
                .expect("held");
        record.packet = Some(pin_crypto::b64_encode(&person.to_relay_payload()));
        write_record(
            &john.doc,
            john.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            &did,
            serde_json::to_vec(&record).unwrap(),
        )
        .await
        .unwrap();
        let z32 = person.public_key().to_z32();
        assert_eq!(
            held_payload(&john.doc, &john.blobs, john.author_id, &z32).await,
            Some(person.to_relay_payload().to_vec())
        );
    }
}
