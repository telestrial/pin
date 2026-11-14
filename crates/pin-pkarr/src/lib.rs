//! Publish and resolve pkarr records — the signed, mutable, identity-keyed pointers
//! Pin uses instead of a server.
//!
//! See Cargo.toml for why this is one crate with two transports. The short version:
//! only the transport is a real capability difference (a browser can't send UDP), and
//! everything above it — packet building, signing, TTL, retries, TXT extraction — was
//! previously written twice and is now written once.

use pkarr::dns::rdata::RData;
use pkarr::{Client, Keypair, PublicKey, SignedPacket};

/// A TXT name/value pair. The wire shape the frontend already speaks (`PkarrTxt`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TxtRecord {
    pub name: String,
    pub value: String,
}

/// Max bytes in one TXT character-string. A longer value is split across indexed
/// records `<prefix>0`, `<prefix>1`, … and rejoined on the way back.
///
/// Not enforced by the DNS layer any more — the JS client this replaced threw past 255,
/// while `simple_dns` splits into several character-strings and rejoins them invisibly.
/// Chunking stays mandatory regardless: it is the convention every already-published
/// record uses, and the ~1000-byte ceiling on the whole packet is a separate limit that
/// chunking does not lift.
mod gate;
pub use gate::{in_flight, set_in_flight, DEFAULT_IN_FLIGHT};

const TXT_MAX: usize = 255;

/// Split a value into indexed TXT records so a long pointer fits under the per-string
/// cap. Generic over the prefix, since the splitting never differed between conventions.
///
/// The frontend has a parallel implementation for the conventions IT publishes (`_dir`
/// for an identity document, the rendezvous ticket) — see `src/lib/pkarr.ts`. That is
/// tolerable only because no convention currently crosses implementations: `_c` is
/// written and read here, the others there. The moment one does cross — the Curator
/// reading `_dir`, say — they have to become one, because a reader that cannot rejoin
/// what a writer split is a silent data failure.
pub fn chunk_txt(prefix: &str, value: &str) -> Vec<TxtRecord> {
    value
        .as_bytes()
        .chunks(TXT_MAX)
        .enumerate()
        .map(|(i, part)| TxtRecord {
            name: format!("{prefix}{i}"),
            // Chunks land on byte offsets. Every value we publish is ASCII (share URLs,
            // tickets, base64), so this cannot split a multi-byte character —
            // `from_utf8_lossy` rather than a panic because a corrupted pointer is
            // preferable to taking down a publish, and the guard is unreachable anyway.
            value: String::from_utf8_lossy(part).into_owned(),
        })
        .collect()
}

/// Rejoin a value split by `chunk_txt`. Records arrive fully-qualified
/// (`<prefix>0.<zbase32>`) and in arbitrary order, so match on the prefix and sort by
/// the numeric index. Returns "" when no records match — which is how "nothing is
/// published under this convention" is reported.
pub fn rejoin_txt(records: &[TxtRecord], prefix: &str) -> String {
    let mut parts: Vec<(u32, &str)> = records
        .iter()
        .filter_map(|r| {
            let rest = r.name.strip_prefix(prefix)?;
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            // Reject a bare prefix with no index, so `_c` alone is not read as `_c0`.
            if digits.is_empty() {
                return None;
            }
            digits.parse().ok().map(|i| (i, r.value.as_str()))
        })
        .collect();
    parts.sort_by_key(|(i, _)| *i);
    parts.into_iter().map(|(_, v)| v).collect()
}

/// DNS TTL on every record we publish.
///
/// A REQUEST, not a governor. A reader clamps a packet's smallest record TTL into its
/// own `[minimum_ttl, maximum_ttl]` and gates its cache on the clamped value
/// (`SignedPacket::ttl` feeding `is_expired`, which is what both a relay's dht_service
/// and pkarr's own client cache decide on). So 60 survives only for a reader whose
/// bounds straddle it: against the stock `[300, 86400]` it reads as 300, and against
/// the relays on this machine (`scripts/relay-pkarr.toml`, `[1, 5]`) as 5.
///
/// That 300 is the browser read-after-write lag in its entirety — the relay's own
/// staleness, not ours, and only whoever runs the relay can change it. Publishing a
/// lower number here cannot lower anybody's floor.
///
/// NOT how long the record lives on the DHT: that is Mainline's ~2h expiry, refreshed
/// by keep-alive republishing.
pub const RECORD_TTL_SECS: u32 = 60;

/// Publishes fail transiently — flaky networks, cold-client warmup, and pkarr's own
/// concurrency guard ("A different SignedPacket is being concurrently published for
/// the same PublicKey") when two instances write the same key at once. Retrying the
/// same signed packet after a pause lets the competing publish finish and then lands.
pub const PUBLISH_RETRIES: usize = 3;
const RETRY_DELAY_MS: u32 = 2000;

/// Public relays to fan out to in the browser.
///
/// Exactly the set the vendored JS client used, which is what keeps every record
/// published before this crate existed resolvable.
///
/// Adding more is a false economy, and measured as one: including a third
/// (`relay.pkarr.org`, from the crate's `DEFAULT_RELAYS`) took a sync spec from ~10s to
/// 1.2–1.7m. The fan-out below awaits EVERY relay, so a slow one adds its latency to
/// every publish and every resolve — and it answered health checks in 0.6s, so this is
/// about how long it takes to make a store resolvable, not reachability. More relays
/// subtract resilience under this design rather than adding it; a dead one would cost the
/// full timeout. The wider-overlap argument for read-after-write doesn't pay for that,
/// since the two below are the relays our own records actually live on.
#[cfg(any(target_arch = "wasm32", test))]
const RELAYS: [&str; 2] = ["https://pkarr.pubky.org", "https://pkarr.pubky.app"];

/// The relay set in force, when something has set one.
///
/// Held on both targets although only the browser reads it, so a caller never needs a
/// `cfg` to configure the transport: native publishes and resolves against Mainline
/// directly and has no relay leg to point anywhere. Accepting a list it will not use is
/// the honest shape, because the alternative is every applier branching on target to
/// decide whether the call is legal.
///
/// A `RwLock` rather than a `OnceLock` because the choice is a user's, made on the
/// welcome screen, and a user can change it.
static RELAY_OVERRIDE: std::sync::RwLock<Option<Vec<String>>> = std::sync::RwLock::new(None);

/// Point the browser's publish and resolve at a chosen relay set.
///
/// Until the app sets one, [`RELAYS`] stands in — which is the value every record
/// published before this existed lives on, so an unconfigured build behaves as it
/// always did rather than failing. Once the app owns the default that fallback is the
/// quietest failure left here: it would work, against relays nobody picked.
pub fn set_relays(relays: Vec<String>) {
    *RELAY_OVERRIDE.write().expect("poisoned") = Some(relays);
}

/// The relay set to fan out across, chosen or inherited.
///
/// A set is taken as given, empty included — refusing an empty one belongs to
/// `pin_rpc::relays::Relays::parse`, which is where a configured set is read, and two
/// places enforcing one rule is how they come to disagree about it.
#[cfg(any(target_arch = "wasm32", test))]
fn relays() -> Vec<String> {
    match RELAY_OVERRIDE.read().expect("poisoned").as_ref() {
        Some(chosen) => chosen.clone(),
        None => RELAYS.iter().map(|r| (*r).to_string()).collect(),
    }
}

/// How many times to attempt a DHT lookup. One retry, as a margin: from the kept node a
/// single attempt found a present record 70 times in 70 (`pin-spikes/dht-warmth-probe`),
/// where a node built per call missed about one in four and needed six. Each attempt
/// costs ~2.3s plus the pause, and the record most often looked up and not found is one
/// nobody published — so every attempt past the useful ones is spent on an absence.
#[cfg(not(target_arch = "wasm32"))]
const RESOLVE_ATTEMPTS: usize = 2;

async fn sleep_retry() {
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::TimeoutFuture::new(RETRY_DELAY_MS).await;
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(std::time::Duration::from_millis(RETRY_DELAY_MS as u64)).await;
}

/// Rebuild the ed25519 keypair from a 32-byte seed.
///
/// Seeds rather than keypairs are what cross every boundary in Pin — a keypair object
/// can't travel over IPC or wasm-bindgen, but 32 bytes can, and both engines rebuild
/// it identically.
pub fn keypair_from_seed(seed: &[u8]) -> Result<Keypair, String> {
    let seed32: [u8; 32] = seed
        .try_into()
        .map_err(|_| "seed must be exactly 32 bytes".to_string())?;
    Ok(Keypair::from_secret_key(&seed32))
}

/// Sign arbitrary bytes with the identity keypair a seed implies.
///
/// Here rather than in a crate of its own because this crate already owns the
/// relationship between a seed and the identity key it produces, and the string that
/// names it. Signing something OTHER than a pkarr packet with that key is still the same
/// question — what can this identity assert — so keeping one home for it means no second
/// place can disagree about which key an identity signs with.
///
/// The signature comes back base64 (standard, padded), matching every other place bytes
/// travel through JSON both implementations read.
///
/// CALLERS MUST DOMAIN-SEPARATE. This key also signs pkarr packets, so a message with no
/// distinguishing prefix could in principle be a valid signature for something in
/// another protocol. Each caller prefixes its own constant; see `pin_engagement`.
pub fn sign_detached(seed: &[u8], message: &[u8]) -> Result<String, String> {
    let sig = keypair_from_seed(seed)?.sign(message);
    Ok(pin_crypto::b64_encode(&sig.to_bytes()))
}

/// Verify a detached signature against the key embedded in a `did:dht:` string.
///
/// NO NETWORK. A did:dht identifier IS its ed25519 public key in z-base32, so verifying
/// anyone's signature needs nothing but their identifier — the self-certifying property
/// that made did:dht worth choosing. Which is why an engagement count can be verified
/// on arrival from a stranger we have never resolved and will never fetch.
pub fn verify_detached(did_or_key: &str, message: &[u8], sig_b64: &str) -> Result<(), String> {
    let public_key = parse_key(did_or_key)?;
    let bytes = pin_crypto::b64_decode(sig_b64).ok_or("signature is not base64")?;
    let bytes: [u8; 64] = bytes
        .try_into()
        .map_err(|_| "signature must be 64 bytes".to_string())?;
    public_key
        .verify(message, &ed25519_dalek::Signature::from_bytes(&bytes))
        .map_err(|_| "signature does not verify for this identity".to_string())
}

/// The z-base32 public-key string for a seed — the key a resolver looks up.
pub fn public_key_from_seed(seed: &[u8]) -> Result<String, String> {
    Ok(keypair_from_seed(seed)?.public_key().to_string())
}

/// Build and sign the packet for a set of TXT records.
///
/// Each value must fit one TXT character-string (255 bytes); callers split longer
/// values across indexed records before reaching here.
pub fn build_packet(seed: &[u8], records: &[TxtRecord]) -> Result<SignedPacket, String> {
    let keypair = keypair_from_seed(seed)?;
    let mut builder = SignedPacket::builder();
    for r in records {
        let name = r
            .name
            .as_str()
            .try_into()
            .map_err(|_| format!("bad record name: {}", r.name))?;
        let value = r
            .value
            .as_str()
            .try_into()
            .map_err(|_| format!("record value too long for a TXT string: {}", r.name))?;
        builder = builder.txt(name, value, RECORD_TTL_SECS);
    }
    builder.sign(&keypair).map_err(|e| format!("sign: {e}"))
}

/// Accept either a `did:dht:<key>` or a bare z-base32 key.
pub fn parse_key(did_or_key: &str) -> Result<PublicKey, String> {
    let z = did_or_key.strip_prefix("did:dht:").unwrap_or(did_or_key);
    z.try_into().map_err(|_| format!("bad pkarr key: {z}"))
}

/// Pull the TXT records out of a resolved packet, skipping anything else.
///
/// Names come back fully-qualified (`_c0.<zbase32>`), which is what the frontend's
/// reassembly matches on — it keys off the prefix and index, not the whole name.
pub fn extract_txt(packet: &SignedPacket) -> Vec<TxtRecord> {
    let mut out = Vec::new();
    for rr in packet.all_resource_records() {
        let RData::TXT(txt) = &rr.rdata else { continue };
        let Ok(value) = String::try_from(txt.clone()) else {
            continue;
        };
        out.push(TxtRecord {
            name: rr.name.to_string(),
            value,
        });
    }
    out
}

/// The packet this process last published under each key, by z-base32 key.
///
/// Held so a peer asking for a key this process publishes can be answered from here rather
/// than the DHT. In memory, never in the doc: a keep-alive re-signs every key on a cadence,
/// and writing each fresh packet into the doc would re-mirror the snapshot each time. A
/// restart empties it, and the keep-alive's first pass fills it again.
static PUBLISHED: std::sync::Mutex<std::collections::BTreeMap<String, SignedPacket>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Remember a packet just published, unless one newer is already held — two publishes of
/// one key can finish in either order.
///
/// Public so a server's tests can hold a packet exactly as a publish would. It changes
/// nothing but what this process will hand to a peer that asks.
pub fn remember_published(packet: &SignedPacket) {
    let key = packet.public_key().to_z32();
    let Ok(mut held) = PUBLISHED.lock() else {
        return;
    };
    let newer = held
        .get(&key)
        .is_none_or(|h| packet.timestamp() >= h.timestamp());
    if newer {
        held.insert(key, packet.clone());
    }
}

/// The packet this process last published under a key, in the form a pkarr relay serves —
/// what a reader verifies with `SignedPacket::from_relay_payload` — or `None` when this
/// process has published nothing there.
pub fn published_packet(did_or_key: &str) -> Option<Vec<u8>> {
    let key = parse_key(did_or_key).ok()?.to_z32();
    let held = PUBLISHED.lock().ok()?;
    held.get(&key).map(|p| p.to_relay_payload().to_vec())
}

/// The newest verified packet this process has SEEN under each key — read from the DHT, from
/// a relay, or handed over by a peer — by z-base32 key, oldest first so the bound drops the
/// longest-held.
///
/// What a reader keeps so it can hand somebody's signed packet on: the packet verifies
/// against its own key, so whoever passes it on can only ever pass on something its owner
/// signed. In memory: a caller that wants it to outlast the process stores it itself.
static SEEN: std::sync::Mutex<Seen> = std::sync::Mutex::new(Seen::new());

/// How many keys `SEEN` holds before it drops the oldest.
///
/// A hand-off, not a store: a reader keeps a packet by writing it into its own record
/// moments after the lookup, so this only has to hold a packet until then — through
/// whatever else is looked up meanwhile, which is every channel, tally and member-tree
/// pointer as well as people. At the ~13 lookups a second a home connection sustains
/// (measured 2026-10-21) this is about five minutes of lookups, against seconds needed, and
/// at under a kilobyte a packet it tops out near 4 MB. Too small costs a record saved
/// without its packet, which it gains on that person's next read.
const MAX_SEEN: usize = 4096;

struct Seen {
    packets: std::collections::BTreeMap<String, SignedPacket>,
    order: std::collections::VecDeque<String>,
}

impl Seen {
    const fn new() -> Self {
        Seen {
            packets: std::collections::BTreeMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }
}

/// Remember a packet just verified, unless one newer is already held for its key.
///
/// Public so a caller's tests can hold a packet exactly as a read would.
pub fn remember_seen(packet: &SignedPacket) {
    let key = packet.public_key().to_z32();
    let Ok(mut seen) = SEEN.lock() else {
        return;
    };
    if let Some(held) = seen.packets.get(&key) {
        if held.timestamp() >= packet.timestamp() {
            return;
        }
    } else {
        seen.order.push_back(key.clone());
        while seen.order.len() > MAX_SEEN {
            if let Some(oldest) = seen.order.pop_front() {
                seen.packets.remove(&oldest);
            }
        }
    }
    seen.packets.insert(key, packet.clone());
}

/// The newest packet this process has seen under a key, in the form a pkarr relay serves
/// — what a reader verifies with [`verify_relay_payload`] — or `None` when it has seen none.
pub fn seen_packet(did_or_key: &str) -> Option<Vec<u8>> {
    let key = parse_key(did_or_key).ok()?.to_z32();
    let seen = SEEN.lock().ok()?;
    seen.packets
        .get(&key)
        .map(|p| p.to_relay_payload().to_vec())
}

/// The TXT records of the packet this process last published under a key — what a server
/// compares against the doc to tell whether another of this identity's devices has
/// published since.
pub fn published_records(did_or_key: &str) -> Option<Vec<TxtRecord>> {
    let key = parse_key(did_or_key).ok()?.to_z32();
    let held = PUBLISHED.lock().ok()?;
    held.get(&key).map(extract_txt)
}

/// The TXT records of the packet this process last published under a key, and when it was
/// signed, in seconds since the epoch — what a publisher compares against to tell whether
/// publishing again would say anything new.
///
/// Names come back as they were published: a packet stores each one with its key appended
/// (`_dir0.<key>`), which `extract_txt` keeps and this strips, so the records compare equal
/// to the ones they were built from.
pub fn last_published(did_or_key: &str) -> Option<(Vec<TxtRecord>, u64)> {
    let key = parse_key(did_or_key).ok()?.to_z32();
    let held = PUBLISHED.lock().ok()?;
    let packet = held.get(&key)?;
    let suffix = format!(".{key}");
    let records = extract_txt(packet)
        .into_iter()
        .map(|r| TxtRecord {
            name: r.name.strip_suffix(&suffix).unwrap_or(&r.name).to_string(),
            value: r.value,
        })
        .collect();
    Some((records, packet.timestamp().as_u64() / 1_000_000))
}

/// Open a packet a peer served as the one published under a key: its TXT records and when
/// it was signed, or an error when it is not a valid packet for that key. What a reader of
/// a `get` reply checks, and the same check a pkarr relay's answer gets.
pub fn verify_relay_payload(
    did_or_key: &str,
    payload: &[u8],
) -> Result<(Vec<TxtRecord>, u64), String> {
    let key = parse_key(did_or_key)?;
    let packet = SignedPacket::from_relay_payload(&key, &payload.to_vec().into())
        .map_err(|e| format!("not a packet for {did_or_key}: {e}"))?;
    remember_seen(&packet);
    Ok((extract_txt(&packet), packet.timestamp().as_u64()))
}

/// What putting somebody's signed packet back on the network came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Republished {
    /// Accepted: the packet is published again, with its own signature and timestamp.
    Put,
    /// Refused because the network holds a newer packet under the key. Nothing to put back:
    /// whoever signed that one is keeping the key alive.
    Superseded,
}

/// Open a packet held as a relay serves it, for putting back under `did_or_key`. Refused
/// when it is not a valid packet for that key, so nothing can be put back under a key
/// whose owner did not sign it.
fn held_packet(did_or_key: &str, payload: &[u8]) -> Result<SignedPacket, String> {
    let key = parse_key(did_or_key)?;
    SignedPacket::from_relay_payload(&key, &payload.to_vec().into())
        .map_err(|e| format!("not a packet for {did_or_key}: {e}"))
}

/// What one put's answer means for a re-put: a newer packet held is `Superseded`, any other
/// error a failure to try again.
fn republished(answer: Result<(), pkarr::errors::PublishError>) -> Result<Republished, String> {
    use pkarr::errors::{ConcurrencyError, PublishError};
    match answer {
        Ok(()) => Ok(Republished::Put),
        Err(PublishError::Concurrency(ConcurrencyError::NotMostRecent)) => {
            Ok(Republished::Superseded)
        }
        Err(e) => Err(format!("republish: {e}")),
    }
}

/// What a lookup learned about a key.
///
/// Three outcomes, where pkarr's client gives two: its `resolve` returns an `Option`, so a
/// key nobody published and a network that never answered arrive as the same `None`, and
/// a caller acting on that `None` acts on something nobody said.
#[derive(Debug, Clone)]
pub enum Lookup {
    /// A packet is published under the key; these are its TXT records.
    Found(Vec<TxtRecord>),
    /// Something answered, and nothing is published under the key.
    Absent,
    /// Nothing answered, so whether anything is published is not known. Says why, for a log.
    Unknown(String),
}

/// The records under a key, empty when the network answered that none are published, and
/// an error when nobody answered — for a caller that wants records and must not read the
/// second as the first.
pub async fn lookup_records(did_or_key: &str) -> Result<Vec<TxtRecord>, String> {
    match lookup(did_or_key).await? {
        Lookup::Found(records) => Ok(records),
        Lookup::Absent => Ok(Vec::new()),
        Lookup::Unknown(why) => Err(format!("{did_or_key}: nobody answered: {why}")),
    }
}

impl Lookup {
    /// The records, with an absence and an unknown both read as none — what `resolve`
    /// has always returned, for callers that have not yet been asked to tell them apart.
    pub fn into_records(self) -> Vec<TxtRecord> {
        match self {
            Lookup::Found(records) => records,
            Lookup::Absent | Lookup::Unknown(_) => Vec::new(),
        }
    }
}

/// Settle a DHT query: the newest valid packet it returned, and how many nodes answered.
///
/// A node that answers a lookup without a value is a node saying it holds nothing, so
/// nodes answering and none holding a packet is an absence. No node answering is a node
/// that cannot reach the network, which says nothing about the key.
#[cfg(any(not(target_arch = "wasm32"), test))]
fn settle_dht(newest: Option<&SignedPacket>, responders: usize) -> Lookup {
    match newest {
        Some(packet) => {
            remember_seen(packet);
            Lookup::Found(extract_txt(packet))
        }
        None if responders > 0 => Lookup::Absent,
        None => Lookup::Unknown("no DHT node answered".to_string()),
    }
}

/// One relay's answer to a lookup.
#[cfg(any(target_arch = "wasm32", test))]
enum RelayAnswer {
    Packet(SignedPacket),
    /// A 404: the relay asked Mainline and found nothing.
    NotFound,
    /// No usable answer — unreachable, timed out, rate-limited, an error status, a body
    /// that is not a valid packet for the key.
    Failed(String),
}

/// Settle a relay fan-out: the newest packet any relay returned; else an absence if any
/// relay said it found nothing; else unknown.
///
/// One relay's 404 settles it even when another failed, because the 404 is a relay that
/// asked and was told nothing, where the failure is a relay that said nothing at all.
#[cfg(any(target_arch = "wasm32", test))]
fn settle_relays(answers: Vec<RelayAnswer>) -> Lookup {
    let mut newest: Option<SignedPacket> = None;
    let mut not_found = false;
    let mut failures = Vec::new();
    for answer in answers {
        match answer {
            RelayAnswer::Packet(p) => {
                if newest
                    .as_ref()
                    .is_none_or(|n| p.timestamp() > n.timestamp())
                {
                    newest = Some(p);
                }
            }
            RelayAnswer::NotFound => not_found = true,
            RelayAnswer::Failed(why) => failures.push(why),
        }
    }
    match newest {
        Some(packet) => {
            remember_seen(&packet);
            Lookup::Found(extract_txt(&packet))
        }
        None if not_found => Lookup::Absent,
        None if failures.is_empty() => Lookup::Unknown("no relay configured".to_string()),
        None => Lookup::Unknown(failures.join("; ")),
    }
}

// --- Browser transport: public relays over HTTP -------------------------------

/// One client PER relay, rather than one multi-relay client.
///
/// The multi-relay client cancels the remaining relays as soon as one answers, so a
/// publish reliably lands on exactly ONE relay — and then a resolve that happens to
/// ask a different relay reads stale data. That asymmetry is what made a just-
/// published post invisible to a subscriber for minutes. Separate clients let us fan a
/// write out to every relay and gather every answer on read.
#[cfg(target_arch = "wasm32")]
fn relay_clients(timeout_ms: u64) -> Result<Vec<Client>, String> {
    relays()
        .into_iter()
        .map(|relay| {
            let mut b = Client::builder();
            b.no_dht();
            b.relays(&[relay.as_str()])
                .map_err(|e| format!("relay {relay}: {e}"))?;
            b.request_timeout(std::time::Duration::from_millis(timeout_ms));
            b.build().map_err(|e| format!("relay client: {e}"))
        })
        .collect()
}

#[cfg(target_arch = "wasm32")]
const PUBLISH_TIMEOUT_MS: u64 = 15000;

/// Also the gather window for a resolve. Too short and a fast relay serving a STALE
/// packet wins before the slower relay holding the fresh one can answer — so give the
/// gather real room rather than optimizing for the miss case.
#[cfg(target_arch = "wasm32")]
const RESOLVE_TIMEOUT_MS: u64 = 12000;

/// Publish to every relay and succeed if any accepts.
///
/// A relay that failed this round simply won't carry the packet until the next publish
/// or keep-alive re-fans it; we only retry the whole fan-out when every relay failed.
#[cfg(target_arch = "wasm32")]
pub async fn publish(seed: &[u8], records: &[TxtRecord]) -> Result<(), String> {
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let published = publish_inner(seed, records).await;
    gate.published(published.is_ok());
    published
}

#[cfg(target_arch = "wasm32")]
async fn publish_inner(seed: &[u8], records: &[TxtRecord]) -> Result<(), String> {
    let packet = build_packet(seed, records)?;
    let clients = relay_clients(PUBLISH_TIMEOUT_MS)?;
    let mut last_err = String::new();
    for attempt in 0..PUBLISH_RETRIES {
        if attempt > 0 {
            sleep_retry().await;
        }
        // Concurrently, not in sequence: relays are independent, and awaiting them one
        // at a time would multiply the timeout by the relay count.
        let results =
            futures_buffered::join_all(clients.iter().map(|c| c.publish(&packet, None))).await;
        let mut any_ok = false;
        for r in results {
            match r {
                Ok(()) => any_ok = true,
                Err(e) => last_err = format!("publish: {e}"),
            }
        }
        if any_ok {
            remember_published(&packet);
            return Ok(());
        }
    }
    Err(if last_err.is_empty() {
        "pkarr publish failed on all relays".to_string()
    } else {
        last_err
    })
}

/// Put a packet somebody else signed back on every relay, unchanged, through the gate.
///
/// See the native [`republish`]. A relay forwards an accepted PUT to Mainline before it
/// answers, and refuses a packet older than the one it holds with a 409, which pkarr reads
/// as `NotMostRecent` (measured, `pin-spikes/repost-probe`). Put back when any relay took
/// it; superseded when none took it and one held newer.
#[cfg(target_arch = "wasm32")]
pub async fn republish(did_or_key: &str, payload: &[u8]) -> Result<Republished, String> {
    let packet = held_packet(did_or_key, payload)?;
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let clients = relay_clients(PUBLISH_TIMEOUT_MS)?;
    let answers =
        futures_buffered::join_all(clients.iter().map(|c| c.publish(&packet, None))).await;
    let mut outcome: Result<Republished, String> = Err("no relay configured".to_string());
    for answer in answers {
        match (republished(answer), &outcome) {
            (Ok(Republished::Put), _) => outcome = Ok(Republished::Put),
            (Ok(Republished::Superseded), Err(_)) => outcome = Ok(Republished::Superseded),
            (Err(e), Err(_)) => outcome = Err(e),
            _ => {}
        }
    }
    gate.published(outcome.is_ok());
    outcome
}

/// Ask every relay and settle their answers into one [`Lookup`].
///
/// A plain HTTP GET per relay rather than pkarr's relay client, because that client
/// returns an `Option` and drops the status: a 404 (the relay asked Mainline and found
/// nothing) and a timeout or a 429 arrive as the same `None`. The status is the only
/// place the browser can tell an absence from a relay that never answered. The relays
/// are asked at once, and newest wins across them — a relay serving a superseded packet
/// is the ordinary case behind a cache.
#[cfg(target_arch = "wasm32")]
pub async fn lookup(did_or_key: &str) -> Result<Lookup, String> {
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let outcome = lookup_inner(did_or_key).await;
    gate.looked_up(&outcome);
    outcome
}

#[cfg(target_arch = "wasm32")]
async fn lookup_inner(did_or_key: &str) -> Result<Lookup, String> {
    let public_key = parse_key(did_or_key)?;
    let http = reqwest::Client::new();
    // Ask every relay at once — the timeout is a GATHER WINDOW, so asking them in
    // sequence would spend it once per relay instead of once in total.
    let answers = futures_buffered::join_all(
        relays()
            .iter()
            .map(|relay| ask_relay(&http, relay, &public_key)),
    )
    .await;
    Ok(settle_relays(answers))
}

#[cfg(target_arch = "wasm32")]
async fn ask_relay(http: &reqwest::Client, relay: &str, key: &PublicKey) -> RelayAnswer {
    let url = format!("{}/{}", relay.trim_end_matches('/'), key.to_z32());
    let response = match http
        .get(&url)
        .timeout(std::time::Duration::from_millis(RESOLVE_TIMEOUT_MS))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return RelayAnswer::Failed(format!("{relay}: {e}")),
    };
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return RelayAnswer::NotFound;
    }
    if !status.is_success() {
        return RelayAnswer::Failed(format!("{relay}: {status}"));
    }
    let body = match response.bytes().await {
        Ok(b) => b,
        Err(e) => return RelayAnswer::Failed(format!("{relay}: {e}")),
    };
    match SignedPacket::from_relay_payload(key, &body) {
        Ok(packet) => RelayAnswer::Packet(packet),
        Err(e) => RelayAnswer::Failed(format!("{relay}: invalid packet: {e}")),
    }
}

/// The TXT records under a key, with an absence and an unknown both read as none.
#[cfg(target_arch = "wasm32")]
pub async fn resolve(did_or_key: &str) -> Result<Vec<TxtRecord>, String> {
    Ok(lookup(did_or_key).await?.into_records())
}

// --- Native transport: the Mainline DHT directly ------------------------------

/// The one Mainline node this process publishes and resolves through.
///
/// One node, kept, because a new node starts from an empty routing table: joining takes
/// ~3s, and a lookup made from it misses a record that is there. Measured
/// (`pin-spikes/dht-warmth-probe`, single attempts): a node built per call read a just-
/// published record back 27 times in 35, a kept node 35 in 35.
#[cfg(not(target_arch = "wasm32"))]
static DHT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();

/// The process's Mainline client, built on first use.
///
/// With NO CACHE. pkarr's `resolve_most_recent` returns the newest of its cache and what
/// the network answered, and `publish` puts the packet in the cache — so a cached client
/// reads its own publish back as found whether or not it reached a single node, which is
/// exactly what a read-back check exists to catch. Uncached, every resolve is the network's
/// answer, as it was with a node per call.
#[cfg(not(target_arch = "wasm32"))]
fn dht_client() -> Result<Client, String> {
    if let Some(client) = DHT.get() {
        return Ok(client.clone());
    }
    let mut b = Client::builder();
    b.no_relays();
    b.cache_size(0);
    let built = b.build().map_err(|e| format!("dht client: {e}"))?;
    // Two first callers can both build; the loser's node is dropped and shuts down.
    Ok(DHT.get_or_init(|| built).clone())
}

/// Start joining the DHT now rather than on the first publish or resolve.
///
/// A no-op in a browser, which has no node of its own. Failing here costs nothing: the
/// first call that needs the node builds it.
pub fn warm_up() {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = dht_client();
}

/// Publish straight to the Mainline DHT — no relay, so no relay cache to lag behind.
#[cfg(not(target_arch = "wasm32"))]
pub async fn publish(seed: &[u8], records: &[TxtRecord]) -> Result<(), String> {
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let published = publish_inner(seed, records).await;
    gate.published(published.is_ok());
    published
}

#[cfg(not(target_arch = "wasm32"))]
async fn publish_inner(seed: &[u8], records: &[TxtRecord]) -> Result<(), String> {
    let packet = build_packet(seed, records)?;
    let client = dht_client()?;
    let mut last_err = String::new();
    for attempt in 0..PUBLISH_RETRIES {
        if attempt > 0 {
            sleep_retry().await;
        }
        match client.publish(&packet, None).await {
            Ok(()) => {
                remember_published(&packet);
                return Ok(());
            }
            Err(e) => last_err = format!("publish: {e}"),
        }
    }
    Err(last_err)
}

/// Put a packet somebody else signed back on the DHT, byte for byte, through the gate.
///
/// No key is needed: the signature in `payload` is its owner's, and it keeps its own
/// timestamp, so a put can only fill a gap. Mainline stores a packet whose sequence number
/// (the timestamp) is not lower than the one it holds, and refuses an older one; a majority
/// of the storing nodes refusing comes back as `Superseded`. Measured against Mainline
/// (`pin-spikes/repost-probe`): a keyless client's put of a never-published packet was found
/// by a separate reader with the owner's timestamp, and a put of a packet older than the
/// owner's latest was refused while readers went on finding the latest.
///
/// One attempt: a re-put is asked again by the next read that finds the key absent.
#[cfg(not(target_arch = "wasm32"))]
pub async fn republish(did_or_key: &str, payload: &[u8]) -> Result<Republished, String> {
    let packet = held_packet(did_or_key, payload)?;
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let outcome = republished(dht_client()?.publish(&packet, None).await);
    gate.published(outcome.is_ok());
    outcome
}

/// Look a key up on the DHT, retrying only when no node answered.
///
/// The whole query is gathered and the newest packet taken: the first node to answer can
/// go on serving a superseded packet indefinitely after a republish (measured). An
/// absence is not retried — from the kept node a single attempt found a present record
/// 70 times in 70, so asking again would spend an attempt on the answer just given.
#[cfg(not(target_arch = "wasm32"))]
pub async fn lookup(did_or_key: &str) -> Result<Lookup, String> {
    let gate = gate::gate();
    let _slot = gate.enter().await;
    let outcome = lookup_inner(did_or_key).await;
    gate.looked_up(&outcome);
    outcome
}

#[cfg(not(target_arch = "wasm32"))]
async fn lookup_inner(did_or_key: &str) -> Result<Lookup, String> {
    let public_key = parse_key(did_or_key)?;
    let client = dht_client()?;
    let dht = client
        .dht()
        .ok_or("dht client has no Mainline node")?
        .as_async();
    let mut last = Lookup::Unknown("not asked".to_string());
    for attempt in 0..RESOLVE_ATTEMPTS {
        if attempt > 0 {
            sleep_retry().await;
        }
        last = lookup_once(&dht, &public_key).await;
        if !matches!(last, Lookup::Unknown(_)) {
            break;
        }
    }
    Ok(last)
}

/// One query: the packets it returned, and which nodes answered it.
///
/// Both asks name one target, and mainline runs ONE query per target, adding a second
/// asker to the one in flight — so the nodes reported are the ones that answered the very
/// lookup the packets came from. The stream is opened first so its ask is sent first, and
/// it buffers while the node list is awaited; that await ends when the query does.
#[cfg(not(target_arch = "wasm32"))]
async fn lookup_once(dht: &pkarr::mainline::async_dht::AsyncDht, key: &PublicKey) -> Lookup {
    use futures_lite::StreamExt;

    let target = pkarr::mainline::MutableItem::target_from_key(key.as_bytes(), None);
    let mut items = dht.get_mutable(key.as_bytes(), None, None);
    let responders = dht.get_closest_nodes(target).await;
    let mut newest: Option<SignedPacket> = None;
    while let Some(item) = items.next().await {
        // Verified here as well as by mainline: a packet that will not verify is no answer.
        let Ok(packet) = SignedPacket::try_from(&item) else {
            continue;
        };
        if newest
            .as_ref()
            .is_none_or(|n| packet.timestamp() > n.timestamp())
        {
            newest = Some(packet);
        }
    }
    settle_dht(newest.as_ref(), responders.len())
}

/// The TXT records under a key, with an absence and an unknown both read as none.
#[cfg(not(target_arch = "wasm32"))]
pub async fn resolve(did_or_key: &str) -> Result<Vec<TxtRecord>, String> {
    Ok(lookup(did_or_key).await?.into_records())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both transitions in one test because the set is process-global: two tests
    /// asserting on it would race each other under the default parallel runner, and the
    /// one that lost would report the other's value as a failure of its own.
    #[test]
    fn a_chosen_relay_set_replaces_the_inherited_one() {
        assert_eq!(
            relays(),
            RELAYS.to_vec(),
            "unset falls back to the published pair"
        );
        set_relays(vec!["http://localhost:6881".to_string()]);
        assert_eq!(relays(), vec!["http://localhost:6881".to_string()]);
    }

    #[test]
    fn public_key_from_seed_is_deterministic() {
        let a = public_key_from_seed(&[9u8; 32]).unwrap();
        let b = public_key_from_seed(&[9u8; 32]).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, public_key_from_seed(&[8u8; 32]).unwrap());
    }

    #[test]
    fn seeds_must_be_32_bytes() {
        assert!(keypair_from_seed(&[0u8; 31]).is_err());
        assert!(keypair_from_seed(&[0u8; 33]).is_err());
        assert!(keypair_from_seed(&[0u8; 32]).is_ok());
    }

    #[test]
    fn parse_key_accepts_both_forms() {
        let key = public_key_from_seed(&[4u8; 32]).unwrap();
        let bare = parse_key(&key).unwrap().to_string();
        let prefixed = parse_key(&format!("did:dht:{key}")).unwrap().to_string();
        assert_eq!(bare, key);
        assert_eq!(prefixed, key);
    }

    #[test]
    fn a_built_packet_round_trips_its_txt_records() {
        // The pair that has to agree: what build_packet writes, extract_txt reads back.
        let records = vec![
            TxtRecord {
                name: "_c0".into(),
                value: "sia://one".into(),
            },
            TxtRecord {
                name: "_c1".into(),
                value: "sia://two".into(),
            },
        ];
        let packet = build_packet(&[1u8; 32], &records).unwrap();
        let back = extract_txt(&packet);
        assert_eq!(back.len(), 2);
        // Names resolve fully-qualified, so match on the prefix the callers key off.
        assert!(back[0].name.starts_with("_c0"));
        assert_eq!(back[0].value, "sia://one");
        assert!(back[1].name.starts_with("_c1"));
        assert_eq!(back[1].value, "sia://two");
    }

    /// A held packet opens for the key that signed it, keeping its own bytes, and is refused
    /// under any other: a holder can only ever put back what the key's owner signed.
    #[test]
    fn a_held_packet_opens_only_for_the_key_that_signed_it() {
        let records = vec![TxtRecord {
            name: "_u0".into(),
            value: "sia://held".into(),
        }];
        let packet = build_packet(&[3u8; 32], &records).unwrap();
        let payload = packet.to_relay_payload().to_vec();

        let owner = public_key_from_seed(&[3u8; 32]).unwrap();
        let opened = held_packet(&owner, &payload).expect("its own key");
        assert_eq!(opened.as_bytes(), packet.as_bytes());
        assert_eq!(opened.timestamp(), packet.timestamp());

        let other = public_key_from_seed(&[4u8; 32]).unwrap();
        assert!(held_packet(&other, &payload).is_err());
        assert!(held_packet(&owner, b"not a packet").is_err());
    }

    /// A put that lands is put back; one refused for a newer packet is superseded, which is
    /// no failure; anything else is a failure to try again.
    #[test]
    fn a_republish_answer_reads_as_put_superseded_or_failed() {
        use pkarr::errors::{ConcurrencyError, PublishError, QueryError};
        assert_eq!(republished(Ok(())), Ok(Republished::Put));
        assert_eq!(
            republished(Err(PublishError::Concurrency(
                ConcurrencyError::NotMostRecent
            ))),
            Ok(Republished::Superseded)
        );
        assert!(republished(Err(PublishError::Concurrency(
            ConcurrencyError::ConflictRisk
        )))
        .is_err());
        assert!(republished(Err(PublishError::Query(QueryError::Timeout))).is_err());
    }

    #[test]
    fn an_over_long_value_is_accepted_and_round_trips() {
        // Documents a real difference from the JS client this replaces, which THREW on
        // a value past 255 bytes. simple_dns instead splits it across several TXT
        // character-strings and rejoins them on read, so it round-trips identically.
        //
        // So callers lose a guardrail: forgetting to chunk now yields a working but
        // unconventional record rather than a loud error. Chunking stays mandatory
        // anyway — it's the wire convention already-published records use, and it's
        // unrelated to the ~1000 B ceiling on the whole packet, which still applies.
        let long = "x".repeat(300);
        let records = vec![TxtRecord {
            name: "_c0".into(),
            value: long.clone(),
        }];
        let packet = build_packet(&[1u8; 32], &records).unwrap();
        let back = extract_txt(&packet);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].value, long);
    }

    #[test]
    fn chunks_and_rejoins_a_value_longer_than_one_txt_string() {
        let url = "sia://host/".to_string() + &"a".repeat(600);
        let records = chunk_txt("_c", &url);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].name, "_c0");
        assert_eq!(records[2].name, "_c2");
        assert!(records.iter().all(|r| r.value.len() <= TXT_MAX));
        assert_eq!(rejoin_txt(&records, "_c"), url);
    }

    #[test]
    fn a_short_value_is_one_indexed_record() {
        // Most published pointers fit in one string, so this is the common case — and it
        // has to carry an index. `rejoin_txt` deliberately refuses a bare prefix, so a
        // chunker that named a single record `_c` instead of `_c0` would write pointers
        // that nothing could read back.
        let records = chunk_txt("_c", "short");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].name, "_c0");
        assert_eq!(rejoin_txt(&records, "_c"), "short");

        // And an empty value yields nothing rather than panicking or emitting an empty
        // record. Rejoining nothing is '', which every caller already reads as "absent".
        assert!(chunk_txt("_c", "").is_empty());
        assert_eq!(rejoin_txt(&chunk_txt("_c", ""), "_c"), "");
    }

    #[test]
    fn rejoins_regardless_of_order_and_qualified_names() {
        // What a resolver actually returns: fully-qualified names, arbitrary order.
        let records = vec![
            TxtRecord {
                name: "_c1.abc123".into(),
                value: "world".into(),
            },
            TxtRecord {
                name: "_c0.abc123".into(),
                value: "hello ".into(),
            },
        ];
        assert_eq!(rejoin_txt(&records, "_c"), "hello world");
    }

    #[test]
    fn conventions_do_not_read_each_other_s_records() {
        // One packet can carry several payloads — an identity document holds `_dir`
        // alongside `_iroh` — so a prefix must match only its own chunks.
        let records = vec![
            TxtRecord {
                name: "_dir0.abc".into(),
                value: "directory".into(),
            },
            TxtRecord {
                name: "_iroh0.abc".into(),
                value: "node".into(),
            },
        ];
        assert_eq!(rejoin_txt(&records, "_dir"), "directory");
        assert_eq!(rejoin_txt(&records, "_iroh"), "node");
        assert_eq!(rejoin_txt(&records, "_c"), "");
    }

    #[test]
    fn an_absent_convention_rejoins_to_nothing() {
        assert_eq!(rejoin_txt(&[], "_c"), "");
    }

    fn signed(seed: u8, value: &str) -> SignedPacket {
        build_packet(
            &[seed; 32],
            &[TxtRecord {
                name: "_v".to_string(),
                value: value.to_string(),
            }],
        )
        .unwrap()
    }

    fn values(lookup: &Lookup) -> Vec<String> {
        match lookup {
            Lookup::Found(records) => records.iter().map(|r| r.value.clone()).collect(),
            _ => panic!("expected Found, got {lookup:?}"),
        }
    }

    #[test]
    fn a_published_packet_is_held_newest_first_and_verifies_from_its_key() {
        let seed = [42u8; 32];
        let older = signed(42, "older");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let newer = signed(42, "newer");
        remember_published(&newer);
        remember_published(&older);

        let key = public_key_from_seed(&seed).unwrap();
        let payload = published_packet(&format!("did:dht:{key}")).expect("held");
        let packet = SignedPacket::from_relay_payload(&parse_key(&key).unwrap(), &payload.into())
            .expect("verifies against its own key");
        assert_eq!(values(&Lookup::Found(extract_txt(&packet))), vec!["newer"]);
        assert!(published_packet(&public_key_from_seed(&[43u8; 32]).unwrap()).is_none());
    }

    #[test]
    fn a_served_packet_verifies_only_against_its_own_key() {
        let packet = signed(44, "served");
        let payload = packet.to_relay_payload().to_vec();
        let own = public_key_from_seed(&[44u8; 32]).unwrap();
        let (records, at) = verify_relay_payload(&own, &payload).expect("its own key");
        assert_eq!(values(&Lookup::Found(records)), vec!["served"]);
        assert_eq!(at, packet.timestamp().as_u64());
        let other = public_key_from_seed(&[45u8; 32]).unwrap();
        assert!(verify_relay_payload(&other, &payload).is_err());
    }

    #[test]
    fn a_dht_query_settles_by_whether_anyone_answered() {
        let packet = signed(1, "here");
        assert_eq!(values(&settle_dht(Some(&packet), 0)), vec!["here"]);
        assert!(matches!(settle_dht(None, 8), Lookup::Absent));
        assert!(matches!(settle_dht(None, 0), Lookup::Unknown(_)));
    }

    #[test]
    fn relays_settle_to_the_newest_packet_any_of_them_returned() {
        let older = signed(1, "older");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let newer = signed(1, "newer");
        let got = settle_relays(vec![
            RelayAnswer::Packet(newer),
            RelayAnswer::NotFound,
            RelayAnswer::Packet(older),
        ]);
        assert_eq!(values(&got), vec!["newer"]);
    }

    #[test]
    fn one_relay_saying_not_found_is_an_absence_even_beside_a_failure() {
        let got = settle_relays(vec![
            RelayAnswer::Failed("429".to_string()),
            RelayAnswer::NotFound,
        ]);
        assert!(matches!(got, Lookup::Absent), "{got:?}");
    }

    #[test]
    fn relays_that_all_failed_are_unknown_never_absent() {
        let got = settle_relays(vec![
            RelayAnswer::Failed("timed out".to_string()),
            RelayAnswer::Failed("503".to_string()),
        ]);
        assert!(
            matches!(got, Lookup::Unknown(ref why) if why.contains("503")),
            "{got:?}"
        );
        assert!(matches!(settle_relays(vec![]), Lookup::Unknown(_)));
    }

    /// A seed nobody else uses. Not a constant: a seed of repeated bytes is one somebody's
    /// test node already publishes under (found the first time this ran).
    fn random_seed() -> [u8; 32] {
        use std::hash::{BuildHasher, Hasher};
        std::array::from_fn(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.finish() as u8
        })
    }

    /// Against the real Mainline DHT, so ignored by default:
    /// `cargo test -p pin-pkarr -- --ignored --nocapture`. A throwaway key is published
    /// and must come back Found; a fresh key nobody published must come back Absent —
    /// the outcome this exists to separate from Unknown.
    #[test]
    #[ignore]
    fn live_mainline_tells_found_from_absent() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let seed = random_seed();
            let records = vec![TxtRecord {
                name: "_v".to_string(),
                value: "live".to_string(),
            }];
            publish(&seed, &records).await.expect("publish");
            let key = public_key_from_seed(&seed).unwrap();
            let found = lookup(&key).await.unwrap();
            println!("published key: {found:?}");
            assert_eq!(values(&found), vec!["live"]);

            let nobody = public_key_from_seed(&random_seed()).unwrap();
            let absent = lookup(&nobody).await.unwrap();
            println!("unpublished key: {absent:?}");
            assert!(matches!(absent, Lookup::Absent), "{absent:?}");
        });
    }
}

#[cfg(test)]
mod seen_tests {
    use super::*;

    fn txt(value: &str) -> Vec<TxtRecord> {
        vec![TxtRecord {
            name: "_v".into(),
            value: value.into(),
        }]
    }

    /// The newest packet seen for a key is kept, whatever order they are seen in, and is
    /// handed back in a form that verifies against the key.
    #[test]
    fn the_newest_packet_seen_is_kept_and_verifies() {
        let seed = [201u8; 32];
        let key = public_key_from_seed(&seed).unwrap();
        assert_eq!(seen_packet(&key), None);

        let older = build_packet(&seed, &txt("older")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let newer = build_packet(&seed, &txt("newer")).unwrap();
        remember_seen(&newer);
        remember_seen(&older);

        let held = seen_packet(&key).expect("held");
        let (records, _) = verify_relay_payload(&key, &held).unwrap();
        assert_eq!(records[0].value, "newer");
    }

    /// A packet a peer hands over is remembered as it is verified.
    #[test]
    fn a_verified_relay_payload_is_remembered() {
        let seed = [202u8; 32];
        let key = public_key_from_seed(&seed).unwrap();
        let packet = build_packet(&seed, &txt("from a peer")).unwrap();
        verify_relay_payload(&key, &packet.to_relay_payload()).unwrap();
        let (records, _) = verify_relay_payload(&key, &seen_packet(&key).unwrap()).unwrap();
        assert_eq!(records[0].value, "from a peer");
    }

    /// A relay's answer is remembered where the fan-out is settled — the browser's path.
    #[test]
    fn a_settled_relay_answer_is_remembered() {
        let seed = [204u8; 32];
        let key = public_key_from_seed(&seed).unwrap();
        let packet = build_packet(&seed, &txt("from a relay")).unwrap();
        assert!(matches!(
            settle_relays(vec![RelayAnswer::NotFound, RelayAnswer::Packet(packet)]),
            Lookup::Found(_)
        ));
        assert!(seen_packet(&key).is_some());
    }

    /// A DHT answer is remembered where it is settled.
    #[test]
    fn a_settled_dht_answer_is_remembered() {
        let seed = [203u8; 32];
        let key = public_key_from_seed(&seed).unwrap();
        let packet = build_packet(&seed, &txt("from the dht")).unwrap();
        assert!(matches!(settle_dht(Some(&packet), 3), Lookup::Found(_)));
        assert!(seen_packet(&key).is_some());
    }
}
