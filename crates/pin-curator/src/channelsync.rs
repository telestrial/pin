//! Live-sync each subscribed channel from its author's node — the subscriber half of
//! the content-resolution ladder's top rung, and the counterpart to `channeldoc`.
//!
//! What it buys is latency. The polling rung below re-resolves every subscribed channel
//! on a slow cadence, which is what makes a channel readable at all; this imports the
//! author's channel doc and is then PUSHED their writes as they happen. A channel whose
//! author publishes no ticket, or is offline, or unreachable, is the ordinary case and
//! not an error — it simply stays on the rung below.
//!
//! IT LANDS WHERE THE POLLING RUNG LANDS. A pushed manifest is written to
//! `sub/<channelID>`, the same record a resolved one goes to, sealed exactly as it
//! arrived. So the two rungs are indistinguishable downstream, they share the one
//! recency guard (see `is_older_than_cached`), and the frontend needs no second path:
//! whatever renders is already watching that record through the doc's change feed.
//!
//! COUNTS RIDE THE SAME IMPORT. A channel's published tallies live in that same replica,
//! so a subscriber already holding it is pushed a count the moment its author folds one —
//! where the floor rung has to resolve a pkarr pointer and download a Sia object to learn
//! the same thing. They land in `tally/<id>:<subject>`, the one address this identity's
//! screens read, written through the same `cache_tally` the floor writes with, so the
//! recency guard decides between the two rungs rather than whichever ran last.
//!
//! Writes only, though: an author who deletes a tally (an unlike taking a count to zero
//! removes the record) leaves the cached copy behind, and the floor rung's pass is what
//! drops it. Counts get faster here; correctness still comes from below.
//!
//! That guard matters more here than it looks. A tab resolves through pkarr relays that
//! lag the DHT by minutes, so its own polling pass can easily find an OLDER manifest
//! than one that arrived by push. Writing it anyway would un-publish a post. Both
//! writers going through the same comparison is what makes the two rungs safe to run at
//! once.
//!
//! NO SPAWNING. Each imported doc gives an event stream, and they are merged into one
//! stream this loop's own task polls. Spawning a pump per channel would need a task
//! bound that differs by target — the executor is the caller's business, and pushing
//! that difference down here is exactly what the shared crate exists to avoid.

use std::collections::{HashMap, HashSet};
use std::str::FromStr as _;
use std::time::Duration;

use iroh::EndpointAddr;
use iroh_blobs::api::Store;
use iroh_docs::{
    api::Doc, engine::LiveEvent, store::Query, AuthorId, Capability, DocTicket, NamespaceId,
};
use n0_future::{boxed::BoxStream, StreamExt as _};
use pin_derive::record_key;
use pin_engagement::Aggregate;

use crate::channeldoc::{manifest_key, TICKET_PREFIX};
use crate::engagement::{conversation_key, tally_key};
use crate::{cache_tally, is_older_than_cached, read_record, read_settings, SUB_COLLECTION};

/// Everything a pass needs, gathered by whichever engine is running it.
pub struct ChannelSyncContext {
    /// The identity's own doc: where the subscription list is read from and where a
    /// pushed manifest is written to.
    pub doc: Doc,
    pub blobs: Store,
    pub author_id: AuthorId,
    pub docs: iroh_docs::api::DocsApi,
    /// The Sia AppKey, for the settings key. Each channel's own key comes from the
    /// subscription entry.
    pub app_key: [u8; 32],
    /// The resolution queue, for the people a cached conversation names.
    pub asks: crate::Asks,
}

/// What one reconcile pass did. Reported when the loop re-checks its subscriptions, not
/// on every pushed manifest — those are counted into the next report.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChannelSyncOutcome {
    /// Channels newly imported this pass — a live sync that didn't exist before.
    pub imported: usize,
    /// Channels currently being live-synced, including the ones imported this pass.
    pub watching: usize,
    /// Subscribed channels whose author publishes no resolvable ticket, or whose manifest is
    /// not cached yet, so the key the ticket is found under is not known. Ordinary: they
    /// keep being served by the polling rung.
    pub unavailable: usize,
    /// Channels that failed to import. The next pass retries.
    pub failed: usize,
    /// Of `imported`, the ones that needed no DHT lookup: the doc's capability was held and
    /// the crawl's record of the author said where to dial.
    pub held: usize,
    /// Manifests pushed into `sub/<id>` since the last report.
    pub pushed: usize,
    /// Pushed manifests refused for being older than what's cached.
    pub stale: usize,
    /// Published counts cached into `tally/<id>:<subject>` since the last report.
    pub tallies: usize,
    /// Published conversations cached into `thread/<id>:<subject>` since the last report.
    pub threads: usize,
}

/// One channel this instance is live-syncing.
struct Watched {
    /// The channel's K — to open a pushed manifest for the recency check.
    key: [u8; 32],
    /// Its author's did:dht, which everything read from the replica must be signed by. The
    /// replica is the author's alone to write, but what it carries is checked like anything
    /// else, so a value is trusted for its signature rather than for the road it took.
    author: String,
    /// The imported replica, read when its stream says something arrived.
    doc: Doc,
}

/// Import any subscribed channel not already being watched, and drop the ones no longer
/// subscribed.
///
/// Never gives up the whole pass for one channel: an author who can't be reached must
/// not stop the rest from being watched.
async fn reconcile(
    ctx: &ChannelSyncContext,
    watched: &mut HashMap<String, Watched>,
    events: &crate::drain::Drain<(String, LiveEvent)>,
) -> Result<ChannelSyncOutcome, String> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key).await?;
    let reading = crate::reading::read_now(&ctx.doc, &ctx.blobs, ctx.author_id, &settings).await;
    let wanted = crate::wanted_channels(&settings, &reading);
    let mut outcome = ChannelSyncOutcome::default();

    // A channel no longer read stops being watched. Its stream is left in the drain to
    // end on its own — dropping the `Doc` is what stops the sync, and a stray event for
    // a channel we no longer watch is ignored below. Only on a complete set, for the reason
    // the pull loop's drop waits: an unsettled follow is missing for want of a reading.
    if reading.settled() {
        let keep: std::collections::HashSet<&str> = wanted.iter().map(|(id, _, _)| *id).collect();
        watched.retain(|id, _| keep.contains(id.as_str()));
    }

    for (channel_id, channel_key_b64, author) in &wanted {
        if watched.contains_key(*channel_id) {
            continue;
        }
        let Some(k) = pin_crypto::channel_key_from_base64(channel_key_b64) else {
            outcome.failed += 1;
            continue;
        };
        // The ticket is found under the content key, and that comes from the manifest the
        // pull loop caches. None yet means that has not landed, so there is no ticket to
        // look for; the next pass tries again.
        let Some(content) = crate::held_content_key(
            &ctx.doc,
            &ctx.blobs,
            ctx.author_id,
            &ctx.app_key,
            &settings,
            channel_id,
            &k,
            author,
        )
        .await
        else {
            outcome.unavailable += 1;
            continue;
        };
        match import_channel(ctx, channel_id, author, &content.key).await {
            Ok(Some((doc, stream, looked_up))) => {
                events.add(stream);
                if !looked_up {
                    outcome.held += 1;
                }
                let w = Watched {
                    key: k,
                    author: (*author).to_string(),
                    doc,
                };
                // What a replica already holds is not re-emitted when it is re-imported,
                // so an instance that restarts would otherwise learn a channel's counts
                // only when the floor rung next ran.
                let (tallies, threads) = scan_values(ctx, channel_id, &w).await;
                outcome.tallies += tallies;
                outcome.threads += threads;
                watched.insert((*channel_id).to_string(), w);
                outcome.imported += 1;
            }
            Ok(None) => outcome.unavailable += 1,
            Err(_) => outcome.failed += 1,
        }
    }

    outcome.watching = watched.len();
    Ok(outcome)
}

/// Import one channel's doc and live-sync it from its author.
///
/// What an import needs is the doc's read capability and somewhere to dial. Both are held
/// when this channel was imported before and the crawl has read its author: the
/// capability in `doc-cap/<channelID>`, written the first time, and the author's endpoints
/// in their `directory/<did>` record. Only what is missing sends this to the DHT for the
/// author's ticket — which is also where a capability is first learned, and where an
/// author the crawl has not read yet is found.
///
/// `Ok(None)` when there is no capability or nowhere to dial: an author who publishes no
/// ticket, or is unreachable, is the ordinary case and the channel stays on the polling
/// rung. A capability with no address is not imported, because a replica dialing nobody
/// would be counted as watched and never looked at again. The flag says whether a lookup
/// was made.
///
/// Subscribes BEFORE starting sync, so the first reconciliation's events can't be
/// missed: that initial catch-up is the one we most want to see.
#[allow(clippy::type_complexity)]
async fn import_channel(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    author: &str,
    content_key: &[u8; 32],
) -> Result<Option<(Doc, BoxStream<(String, LiveEvent)>, bool)>, String> {
    let held = held_namespace(ctx, channel_id).await;
    let mut nodes = held_reach(ctx, author).await;
    let mut namespace = held;
    let looked_up = namespace.is_none() || nodes.is_empty();
    if looked_up {
        if let Some(DocTicket {
            capability,
            nodes: found,
        }) = resolve_ticket(channel_id, content_key).await?
        {
            let id = capability.id();
            if held != Some(id) {
                remember_namespace(ctx, channel_id, id).await?;
            }
            namespace = Some(id);
            nodes.extend(found);
        }
    }
    let Some(namespace) = namespace else {
        return Ok(None);
    };
    if nodes.is_empty() {
        return Ok(None);
    }

    // Read, whatever the ticket carried: a subscriber never writes to its author's doc.
    let doc = ctx
        .docs
        .import_namespace(Capability::Read(namespace))
        .await
        .map_err(|e| format!("{channel_id}: import: {e}"))?;
    let stream = doc
        .subscribe()
        .await
        .map_err(|e| format!("{channel_id}: subscribe: {e}"))?;
    let asked = short_peers(&nodes);
    doc.start_sync(nodes)
        .await
        .map_err(|e| format!("{channel_id}: start sync: {e}"))?;
    log::info!(
        "curator channel sync: {channel_id} from {author}: doc {} syncing with {asked} ({})",
        namespace.fmt_short(),
        if looked_up { "ticket" } else { "held" }
    );

    let id = channel_id.to_string();
    let tagged: BoxStream<(String, LiveEvent)> = Box::pin(stream.filter_map(move |ev| match ev {
        Ok(ev) => Some((id.clone(), ev)),
        Err(e) => {
            log::warn!("curator channel sync: {id}: an event arrived as an error: {e}");
            None
        }
    }));
    Ok(Some((doc, tagged, looked_up)))
}

/// The author's ticket for a channel's live doc, `None` when none is published or nobody
/// answered — either way there is no live path to this author right now.
async fn resolve_ticket(
    channel_id: &str,
    content_key: &[u8; 32],
) -> Result<Option<DocTicket>, String> {
    let seed = pin_derive::channel_doc_ticket_seed(content_key);
    let public_key = pin_pkarr::public_key_from_seed(&seed)?;
    let Ok(records) = pin_pkarr::resolve(&public_key).await else {
        return Ok(None);
    };
    let raw = pin_pkarr::rejoin_txt(&records, TICKET_PREFIX);
    if raw.is_empty() {
        return Ok(None);
    }
    DocTicket::from_str(&raw)
        .map(Some)
        .map_err(|e| format!("{channel_id}: bad ticket: {e}"))
}

/// Hand an author's live replicas where the crawl last read them to be.
///
/// Additive: `start_sync` on a doc already syncing records the addresses in the engine's
/// address book and dials each, leaving the peers it had alone. So an author whose device
/// moved is reached again without the replica being imported anew — and an address that
/// has not moved costs one sync round that finds nothing to exchange.
async fn redial_author(ctx: &ChannelSyncContext, watched: &HashMap<String, Watched>, did: &str) {
    let nodes = held_reach(ctx, did).await;
    if nodes.is_empty() {
        return;
    }
    for (channel_id, w) in watched.iter().filter(|(_, w)| w.author == did) {
        match w.doc.start_sync(nodes.clone()).await {
            Ok(()) => log::info!(
                "curator channel sync: {channel_id} from {did}: doc {} redialed {}",
                w.doc.id().fmt_short(),
                short_peers(&nodes)
            ),
            Err(e) => log::warn!("curator channel sync: {channel_id}: redial {did}: {e}"),
        }
    }
}

/// The node ids a sync was asked of, short, for a log line.
pub(crate) fn short_peers(nodes: &[EndpointAddr]) -> String {
    let ids: Vec<String> = nodes.iter().map(|n| n.id.fmt_short().to_string()).collect();
    format!("[{}]", ids.join(" "))
}

/// The cached read capability of a channel's live doc.
///
/// On a private channel a member who has been removed may still hold this. That is no new
/// exposure: the namespace never changes, they held it before, and what the doc carries is
/// sealed under the channel's current key.
#[derive(serde::Serialize, serde::Deserialize)]
struct DocCap {
    namespace: String,
}

async fn held_namespace(ctx: &ChannelSyncContext, channel_id: &str) -> Option<NamespaceId> {
    let raw = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        pin_derive::DOC_CAP_COLLECTION,
        channel_id,
    )
    .await
    .ok()??;
    let cap: DocCap = serde_json::from_slice(&raw).ok()?;
    cap.namespace.parse().ok()
}

async fn remember_namespace(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    namespace: NamespaceId,
) -> Result<(), String> {
    let value = serde_json::to_vec(&DocCap {
        namespace: namespace.to_string(),
    })
    .map_err(|e| format!("{channel_id}: encode capability: {e}"))?;
    crate::write_record(
        &ctx.doc,
        ctx.author_id,
        pin_derive::DOC_CAP_COLLECTION,
        channel_id,
        value,
    )
    .await
}

/// Where the crawl last read this author could be dialed.
async fn held_reach(ctx: &ChannelSyncContext, author: &str) -> Vec<EndpointAddr> {
    crate::peer::addrs_of(&ctx.doc, &ctx.blobs, ctx.author_id, author).await
}

/// Whether an event means something arrived that we should re-read.
///
/// Covers content-ready as well as insert-remote: iroh-blobs content lags the entry
/// metadata, so a reader woken only by insert-remote would intermittently find the
/// value not yet downloadable.
fn is_remote_arrival(event: &LiveEvent) -> bool {
    matches!(
        event,
        LiveEvent::InsertRemote { .. }
            | LiveEvent::ContentReady { .. }
            | LiveEvent::PendingContentReady
    )
}

/// Copy a channel's freshly-pushed manifest into `sub/<id>`, unless it's older than what
/// is already cached.
///
/// Returns whether it wrote. Never throws upward: a manifest that isn't readable yet is
/// the normal state between an entry arriving and its content downloading, and the next
/// event covers it.
async fn push_manifest(ctx: &ChannelSyncContext, channel_id: &str, watched: &Watched) -> Push {
    let Ok(Some(entry)) = watched
        .doc
        .get_one(Query::single_latest_per_key().key_exact(manifest_key()))
        .await
    else {
        return Push::Nothing;
    };
    let Ok(sealed) = ctx.blobs.get_bytes(entry.content_hash()).await else {
        // Content not downloaded yet — a content-ready event will bring us back.
        return Push::Nothing;
    };
    let Ok(sealed_str) = std::str::from_utf8(&sealed) else {
        return Push::Nothing;
    };
    let Ok(json) = pin_channel::open_blob(
        &watched.key,
        sealed_str,
        pin_channel::Signer::Author(&watched.author),
    ) else {
        return Push::Nothing;
    };

    let cached = read_record(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        SUB_COLLECTION,
        channel_id,
    )
    .await
    .ok()
    .flatten();
    if is_older_than_cached(
        &watched.key,
        &watched.author,
        &json,
        cached.as_deref(),
        None,
    ) {
        return Push::Stale;
    }

    match ctx
        .doc
        .set_bytes(
            ctx.author_id,
            record_key(SUB_COLLECTION, channel_id),
            sealed.to_vec(),
        )
        .await
    {
        Ok(_) => Push::Wrote,
        Err(_) => Push::Nothing,
    }
}

enum Push {
    Wrote,
    Stale,
    Nothing,
}

/// What an arriving key names, when it names anything.
///
/// A channel's replica carries its manifest, its counts and its conversations in one
/// keyspace, so an event is routed by what arrived rather than by re-reading everything.
enum Named<'a> {
    Tally(&'a str),
    Conversation(&'a str),
}

fn named(key: &str) -> Option<Named<'_>> {
    if let Some(subject) = tally_subject(key) {
        return Some(Named::Tally(subject));
    }
    conversation_subject(key).map(Named::Conversation)
}

/// The subject a key names, when that key is a published conversation.
fn conversation_subject(key: &str) -> Option<&str> {
    key.strip_prefix(&pin_derive::collection_prefix(
        pin_derive::CONVERSATION_COLLECTION,
    ))
}

/// The subject a key names, when that key is a published tally.
///
/// A channel's replica carries its manifest and its counts in one keyspace, so the event
/// stream is routed by what arrived rather than by re-reading everything: an author who
/// folds fifty subjects at once emits fifty events, and answering each with a full scan
/// would be quadratic in a channel's own size.
fn tally_subject(key: &str) -> Option<&str> {
    key.strip_prefix(&pin_derive::collection_prefix(
        pin_derive::ENGAGEMENT_COLLECTION,
    ))
}

/// The key an event says arrived, for the events that say.
///
/// Content-ready carries a hash rather than a key, which is the whole reason the caller
/// keeps a pending set: an entry can land before the value it points at is downloadable.
fn arrival_key(event: &LiveEvent) -> Option<String> {
    match event {
        LiveEvent::InsertRemote { entry, .. } => {
            Some(String::from_utf8_lossy(entry.key()).to_string())
        }
        _ => None,
    }
}

/// Copy one subject's published tally out of a watched replica and into the cache this
/// identity's screens read.
///
/// `NotReady` is the ordinary state between an entry syncing and its content downloading,
/// and is why it is worth distinguishing from having nothing to do: the caller holds the
/// subject and retries it when content lands, where treating the two alike would drop the
/// count until the floor rung next ran.
/// Copy one subject's published conversation out of a watched replica and into the cache.
///
/// The same three answers a tally push gives, and for the same reason: an entry can sync
/// before its content is downloadable, and treating that as nothing to do would leave the
/// words missing until the floor rung next ran.
async fn push_conversation(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
    content: Option<&pin_channel::ContentKey>,
    subject: &str,
) -> TallyPush {
    let Ok(Some(entry)) = watched
        .doc
        .get_one(Query::single_latest_per_key().key_exact(conversation_key(subject)))
        .await
    else {
        return TallyPush::Nothing;
    };
    let Ok(bytes) = ctx.blobs.get_bytes(entry.content_hash()).await else {
        return TallyPush::NotReady;
    };
    let conversation =
        match open_value::<pin_engagement::Conversation>(ctx, channel_id, watched, content, &bytes)
            .await
        {
            Opened::Value(c) => c,
            Opened::NotReady => return TallyPush::NotReady,
            Opened::Nothing => return TallyPush::Nothing,
        };
    if crate::cache_thread(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        channel_id,
        subject,
        &conversation,
        &ctx.asks,
    )
    .await
    {
        TallyPush::Cached
    } else {
        TallyPush::Nothing
    }
}

async fn push_tally(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
    content: Option<&pin_channel::ContentKey>,
    subject: &str,
) -> TallyPush {
    let Ok(Some(entry)) = watched
        .doc
        .get_one(Query::single_latest_per_key().key_exact(tally_key(subject)))
        .await
    else {
        // No such entry: either never published, or withdrawn. Nothing to cache either
        // way — dropping a cached one is the floor rung's job.
        return TallyPush::Nothing;
    };
    let Ok(bytes) = ctx.blobs.get_bytes(entry.content_hash()).await else {
        return TallyPush::NotReady;
    };
    let aggregate = match open_value::<Aggregate>(ctx, channel_id, watched, content, &bytes).await {
        Opened::Value(a) => a,
        Opened::NotReady => return TallyPush::NotReady,
        Opened::Nothing => return TallyPush::Nothing,
    };
    if cache_tally(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        channel_id,
        subject,
        &aggregate,
    )
    .await
    {
        TallyPush::Cached
    } else {
        TallyPush::Nothing
    }
}

enum TallyPush {
    Cached,
    NotReady,
    Nothing,
}

/// One channel-doc value, opened or not, and whether trying again could change that.
enum Opened<T> {
    Value(T),
    /// Sealed at an epoch whose key this identity has not climbed to yet. Retried when one
    /// lands, where treating it as absent would drop the value until it is next rewritten.
    NotReady,
    Nothing,
}

/// Open a value out of a watched replica.
///
/// With the key the cached manifest names first, and failing that by the epoch the value
/// itself says it was sealed at. The two differ around a removal: the manifest a member has
/// cached can still be at the old epoch while the author is already writing at the new one,
/// and a value is only ever readable at its own.
async fn open_value<T: serde::de::DeserializeOwned>(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
    content: Option<&pin_channel::ContentKey>,
    bytes: &[u8],
) -> Opened<T> {
    if let Some(c) = content {
        if let Some(value) = crate::open_doc_value(&watched.key, c, &watched.author, bytes) {
            return Opened::Value(value);
        }
    }
    let Ok(blob) = std::str::from_utf8(bytes) else {
        return Opened::Nothing;
    };
    let signer = pin_channel::Signer::Author(&watched.author);
    let Ok(epoch) =
        pin_channel::head_epoch(&watched.key, blob, pin_channel::Kind::DocValue, signer)
    else {
        return Opened::Nothing;
    };
    let Some(key) =
        crate::membership::held_key(&ctx.doc, &ctx.blobs, ctx.author_id, channel_id, epoch).await
    else {
        return Opened::NotReady;
    };
    match crate::open_doc_value(&watched.key, &key, &watched.author, bytes) {
        Some(value) => Opened::Value(value),
        None => Opened::Nothing,
    }
}

/// The content key a watched channel's values are sealed under, asked afresh.
///
/// Asked rather than held, because the doc stays put across a rotation while the key moves,
/// so a key captured at import would go stale at exactly the moment it matters. Two local
/// reads; never the network.
async fn content_for(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
) -> Option<pin_channel::ContentKey> {
    let settings = read_settings(&ctx.doc, &ctx.blobs, ctx.author_id, &ctx.app_key)
        .await
        .ok()?;
    crate::held_content_key(
        &ctx.doc,
        &ctx.blobs,
        ctx.author_id,
        &ctx.app_key,
        &settings,
        channel_id,
        &watched.key,
        &watched.author,
    )
    .await
}

/// Cache every tally and conversation a watched replica currently holds, answering how many
/// of each. Used where there is no event to route from: at import, and when a key for the
/// channel lands, which can make readable what arrived before it.
async fn scan_values(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
) -> (usize, usize) {
    let content = content_for(ctx, channel_id, watched).await;
    let tallies = scan_tallies(ctx, channel_id, watched, content.as_ref()).await;
    let threads = scan_conversations(ctx, channel_id, watched, content.as_ref()).await;
    (tallies, threads)
}

async fn scan_conversations(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
    content: Option<&pin_channel::ContentKey>,
) -> usize {
    let Ok(subjects) = crate::list_rkeys(
        &watched.doc,
        ctx.author_id,
        pin_derive::CONVERSATION_COLLECTION,
    )
    .await
    else {
        return 0;
    };
    let mut cached = 0;
    for subject in subjects {
        if matches!(
            push_conversation(ctx, channel_id, watched, content, &subject).await,
            TallyPush::Cached
        ) {
            cached += 1;
        }
    }
    cached
}

async fn scan_tallies(
    ctx: &ChannelSyncContext,
    channel_id: &str,
    watched: &Watched,
    content: Option<&pin_channel::ContentKey>,
) -> usize {
    let Ok(subjects) = crate::list_rkeys(
        &watched.doc,
        ctx.author_id,
        pin_derive::ENGAGEMENT_COLLECTION,
    )
    .await
    else {
        return 0;
    };
    let mut cached = 0;
    for subject in subjects {
        // A value that hasn't downloaded yet is left to the event that says it has.
        if matches!(
            push_tally(ctx, channel_id, watched, content, &subject).await,
            TallyPush::Cached
        ) {
            cached += 1;
        }
    }
    cached
}

/// The tag a key wake carries in place of a channel id. `:` is never in a channelID, which is
/// base32, so a wake cannot be read as a replica's event.
const KEY_WAKE: &str = "key:";

/// The tag a reach wake carries, followed by the did whose crawl record was written.
const REACH_WAKE: &str = "reach:";

/// This identity's own doc, as the two writes this loop acts on: a content key for a channel
/// (the climb), and the crawl's record of a person, which carries where they can be dialed.
async fn own_doc_wakes(doc: &Doc) -> Option<BoxStream<(String, LiveEvent)>> {
    let stream = match doc.subscribe().await {
        Ok(stream) => stream,
        Err(e) => {
            log::warn!(
                "curator channel sync: no own-doc wakes ({e}); a member's climb and an author's move are seen on reconcile alone"
            );
            return None;
        }
    };
    let keys = pin_derive::collection_prefix(pin_derive::CONTENT_KEY_COLLECTION);
    let directories = pin_derive::collection_prefix(pin_derive::DIRECTORY_COLLECTION);
    Some(Box::pin(stream.filter_map(move |ev| {
        let ev = ev
            .map_err(|e| {
                log::warn!("curator channel sync: an own-doc event arrived as an error: {e}")
            })
            .ok()?;
        let tag = own_doc_wake(&ev, &keys, &directories)?;
        Some((tag, ev))
    })))
}

/// The tagged wake an own-doc write is, or `None` for one this loop does not act on.
fn own_doc_wake(event: &LiveEvent, keys: &str, directories: &str) -> Option<String> {
    if let Some(channel) = key_wake_channel(event, keys) {
        return Some(format!("{KEY_WAKE}{channel}"));
    }
    let did = written_rkey(event, directories)?;
    Some(format!("{REACH_WAKE}{did}"))
}

/// The rkey of a record written under `prefix`, by this device or another of this identity's.
fn written_rkey(event: &LiveEvent, prefix: &str) -> Option<String> {
    let entry = match event {
        LiveEvent::InsertLocal { entry } | LiveEvent::InsertRemote { entry, .. } => entry,
        _ => return None,
    };
    let key = std::str::from_utf8(entry.key()).ok()?;
    key.strip_prefix(prefix).map(str::to_string)
}

/// The channel a write of a content key names, from its rkey `<channelID>:<epoch>;`.
fn key_wake_channel(event: &LiveEvent, prefix: &str) -> Option<String> {
    let rkey = written_rkey(event, prefix)?;
    Some(rkey.split(':').next()?.to_string())
}

/// Reconcile subscriptions, then pump pushed manifests until the next reconcile is due —
/// forever.
///
/// Two cadences: `cadence` once every subscribed channel is being watched, and `retry`
/// while any is not. Reconciling is only about WHO to listen to — a manifest arrives the
/// moment its author writes it — so the slow cadence costs nothing, and the fast one
/// exists purely so a ticket that wasn't resolvable a moment ago is picked up promptly.
///
/// Returned rather than spawned, for the same reason the other loops are: the caller
/// owns the executor, and that placement is the one genuine difference between running
/// this natively and running it in a tab.
pub async fn run_channel_sync_loop(
    ctx: ChannelSyncContext,
    cadence: Duration,
    retry: Duration,
    on_pass: impl Fn(Result<ChannelSyncOutcome, String>),
) -> ! {
    let mut watched: HashMap<String, Watched> = HashMap::new();
    // Every replica's events, and this doc's key wakes, read without pause beside the
    // loop: a channel imported mid-reconcile starts syncing at once, and a burst nobody
    // reads stops every doc in the store. See `drain`.
    let (drain, reader, events) =
        crate::drain::drain::<(String, LiveEvent)>("curator channel sync");
    let mut events = Box::pin(events);
    // Carried into the next report: a push happens between reconciles, so counting it
    // there is the only way it gets counted at all.
    let mut pushed = 0usize;
    let mut stale = 0usize;
    let mut tallies = 0usize;
    let mut threads = 0usize;
    // Subjects whose entry has arrived but whose value hasn't downloaded, by channel.
    // Retried when content lands, because nothing else would come back for them.
    let mut pending: HashMap<String, HashSet<String>> = HashMap::new();
    // A content key landing in this identity's own doc — the climb — is what makes values
    // sealed at that epoch readable, so it rescans the channel's replica. The crawl writing
    // somebody's record may say they moved, so their replicas are handed where they are now.
    // Joined into the same pump, tagged so neither can be mistaken for a replica's own event.
    if let Some(wakes) = own_doc_wakes(&ctx.doc).await {
        drain.add(wakes);
    }

    let run = async {
        loop {
            let result = reconcile(&ctx, &mut watched, &drain).await;
            pending.retain(|id, _| watched.contains_key(id));
            // Come back sooner while something is still unwatched. An author's ticket takes
            // a little while to become resolvable after they publish it, so a subscriber
            // that misses it on the first look would otherwise sit out the whole cadence
            // over a few seconds of propagation.
            let wait = match &result {
                Ok(o) if o.unavailable == 0 && o.failed == 0 => cadence,
                _ => retry,
            };
            on_pass(result.map(|mut o| {
                o.pushed = std::mem::take(&mut pushed);
                o.stale = std::mem::take(&mut stale);
                // Added to, not assigned: an import scans the replica it just took on, and
                // that count is already in the outcome.
                o.tallies += std::mem::take(&mut tallies);
                o.threads += std::mem::take(&mut threads);
                o
            }));

            // Wait out the cadence, handling anything pushed in the meantime. The queue never
            // ends, so this always runs to the cadence.
            let pump = async {
                while let Some((channel_id, event)) = events.next().await {
                    if let Some(did) = channel_id.strip_prefix(REACH_WAKE) {
                        redial_author(&ctx, &watched, did).await;
                        continue;
                    }
                    if let Some(id) = channel_id.strip_prefix(KEY_WAKE) {
                        if let Some(w) = watched.get(id) {
                            let (t, c) = scan_values(&ctx, id, w).await;
                            tallies += t;
                            threads += c;
                        }
                        continue;
                    }
                    if !is_remote_arrival(&event) {
                        continue;
                    }
                    // A channel dropped from `watched` between the event and now is no
                    // longer subscribed; its stray events are ignored.
                    let Some(w) = watched.get(&channel_id) else {
                        continue;
                    };
                    let key = arrival_key(&event);
                    // Not known yet means no manifest is cached to read it from, so nothing sealed
                    // under it can be opened: a named value waits as pending, like one whose
                    // content has not downloaded, and the manifest arm below still runs.
                    let content = content_for(&ctx, &channel_id, w).await;
                    match key.as_deref().and_then(named) {
                        // A count landed and the event named it, so nothing else is re-read.
                        Some(Named::Tally(subject)) => {
                            let subject = subject.to_string();
                            let pushed =
                                push_tally(&ctx, &channel_id, w, content.as_ref(), &subject).await;
                            match pushed {
                                TallyPush::Cached => tallies += 1,
                                TallyPush::NotReady => {
                                    pending
                                        .entry(channel_id.clone())
                                        .or_default()
                                        .insert(subject);
                                }
                                TallyPush::Nothing => {}
                            }
                        }
                        Some(Named::Conversation(subject)) => {
                            let subject = subject.to_string();
                            let pushed =
                                push_conversation(&ctx, &channel_id, w, content.as_ref(), &subject)
                                    .await;
                            match pushed {
                                TallyPush::Cached => threads += 1,
                                TallyPush::NotReady => {
                                    pending
                                        .entry(channel_id.clone())
                                        .or_default()
                                        .insert(subject);
                                }
                                TallyPush::Nothing => {}
                            }
                        }
                        // The manifest, or a content event — which says a value downloaded
                        // without saying whose, and is the only thing that brings a tally
                        // waiting on its content back.
                        None => {
                            match push_manifest(&ctx, &channel_id, w).await {
                                Push::Wrote => pushed += 1,
                                Push::Stale => stale += 1,
                                Push::Nothing => {}
                            }
                            // A manifest that just landed may be the first that tells us the key.
                            let content = match content {
                                Some(c) => Some(c),
                                None => content_for(&ctx, &channel_id, w).await,
                            };
                            let content = content.as_ref();
                            for subject in pending.get(&channel_id).cloned().unwrap_or_default() {
                                // Both, because a pending subject records that SOMETHING for it
                                // wasn't downloadable yet and not which. Each retry is a local
                                // lookup that answers Nothing when there is nothing there.
                                let mut settled =
                                    match push_tally(&ctx, &channel_id, w, content, &subject).await
                                    {
                                        TallyPush::Cached => {
                                            tallies += 1;
                                            true
                                        }
                                        TallyPush::Nothing => true,
                                        TallyPush::NotReady => false,
                                    };
                                settled &= match push_conversation(
                                    &ctx,
                                    &channel_id,
                                    w,
                                    content,
                                    &subject,
                                )
                                .await
                                {
                                    TallyPush::Cached => {
                                        threads += 1;
                                        true
                                    }
                                    TallyPush::Nothing => true,
                                    TallyPush::NotReady => false,
                                };
                                if settled {
                                    if let Some(set) = pending.get_mut(&channel_id) {
                                        set.remove(&subject);
                                    }
                                }
                            }
                        }
                    }
                }
                n0_future::time::sleep(wait).await;
            };
            n0_future::future::race(pump, n0_future::time::sleep(wait)).await;
        }
    };
    n0_future::future::race(reader, run).await;
    unreachable!("the reader and the loop both run forever")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_value_sealed_past_the_cached_epoch_waits_for_its_key_then_caches() {
        // Around a removal a member's cached manifest can still be at the old epoch while the
        // author writes at the new one. A conversation opened only with the manifest's key was
        // read as absent and dropped; it is opened by its own epoch, and waits for that key.
        let world = crate::testnet::World::new();
        let author = crate::testnet::Identity::new(&world, 1).await;
        let bob = crate::testnet::Identity::new(&world, 2).await;
        let k = author.channel_key();
        let channel_id = pin_crypto::channel_id(&k);
        let at = |epoch| pin_channel::ContentKey {
            epoch,
            key: pin_derive::channel_content_key(&author.app_key, &channel_id, epoch),
        };
        let value = crate::seal_doc_value(
            &pin_channel::Sealing {
                channel_key: &k,
                content: at(1),
                publish_read_key: false,
                signer: pin_derive::did_dht_seed(&author.app_key),
            },
            &pin_engagement::Conversation {
                comments: Vec::new(),
                updated_at: "2026-10-02T00:00:00Z".into(),
                withheld: Vec::new(),
            },
        )
        .unwrap();
        let replica = bob.docs.create().await.unwrap();
        replica
            .set_bytes(bob.author_id, conversation_key("subject-1"), value)
            .await
            .unwrap();
        let ctx = ChannelSyncContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            docs: bob.docs.clone(),
            app_key: bob.app_key,
            asks: Default::default(),
        };
        let watched = Watched {
            key: k,
            author: author.did.clone(),
            doc: replica,
        };
        let cached_epoch = at(0);
        let push = || {
            push_conversation(
                &ctx,
                &channel_id,
                &watched,
                Some(&cached_epoch),
                "subject-1",
            )
        };

        assert!(matches!(push().await, TallyPush::NotReady));

        // The climb lands the key for the value's own epoch.
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::CONTENT_KEY_COLLECTION,
            &pin_derive::content_key_rkey(&channel_id, 1),
            serde_json::to_vec(&serde_json::json!({
                "key": pin_crypto::channel_key_to_base64(&at(1).key),
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        assert!(matches!(push().await, TallyPush::Cached));
    }

    #[tokio::test]
    async fn a_held_capability_and_a_crawled_author_import_with_no_lookup() {
        // The restart case: the doc's capability was learned on an earlier import and the
        // crawl has read the author, so nothing about the import needs the DHT.
        let world = crate::testnet::World::new();
        let author = crate::testnet::Identity::new(&world, 1).await;
        let bob = crate::testnet::Identity::new(&world, 2).await;
        let ctx = ChannelSyncContext {
            doc: bob.doc.clone(),
            blobs: bob.blobs.clone(),
            author_id: bob.author_id,
            docs: bob.docs.clone(),
            app_key: bob.app_key,
            asks: Default::default(),
        };
        let channel_id = "yuq7aw4ke7u4pngi";
        let namespace = iroh_docs::NamespaceSecret::from_bytes(&[9u8; 32]).id();

        remember_namespace(&ctx, channel_id, namespace)
            .await
            .unwrap();
        assert_eq!(held_namespace(&ctx, channel_id).await, Some(namespace));

        let node_id = "1238ae212c14022ec58c4d4f3a8d97c88308caa7bee544a930bd9902c7d40ee1";
        crate::write_record(
            &bob.doc,
            bob.author_id,
            pin_derive::DIRECTORY_COLLECTION,
            &author.did,
            serde_json::to_vec(&serde_json::json!({
                "reach": [{ "nodeID": node_id, "relay": "https://relay.example./" }],
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(held_reach(&ctx, &author.did).await.len(), 1);

        let (_, _, looked_up) = import_channel(&ctx, channel_id, &author.did, &[0u8; 32])
            .await
            .unwrap()
            .expect("imported from what is held");
        assert!(
            !looked_up,
            "an import with everything held made a DHT lookup"
        );
    }

    #[test]
    fn a_content_key_write_names_its_channel() {
        let id = iroh_docs::sync::RecordIdentifier::new(
            iroh_docs::NamespaceId::from(&[1u8; 32]),
            iroh_docs::AuthorId::from(&[2u8; 32]),
            "content-key/yuq7aw4ke7u4pngi:1;",
        );
        let record = iroh_docs::sync::Record::new(iroh_blobs::Hash::from([3u8; 32]), 1, 0);
        let event = LiveEvent::InsertLocal {
            entry: iroh_docs::sync::Entry::new(id, record),
        };
        let prefix = pin_derive::collection_prefix(pin_derive::CONTENT_KEY_COLLECTION);
        assert_eq!(
            key_wake_channel(&event, &prefix).as_deref(),
            Some("yuq7aw4ke7u4pngi")
        );
        assert_eq!(key_wake_channel(&event, "membership/"), None);
    }

    #[test]
    fn a_crawl_record_written_wakes_a_redial_of_its_person() {
        let keys = pin_derive::collection_prefix(pin_derive::CONTENT_KEY_COLLECTION);
        let directories = pin_derive::collection_prefix(pin_derive::DIRECTORY_COLLECTION);
        let did = "did:dht:abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrst";
        let wake = |key: &str| own_doc_wake(&arrival(key), &keys, &directories);
        assert_eq!(
            wake(&format!("{directories}{did}")).as_deref(),
            Some(format!("{REACH_WAKE}{did}").as_str())
        );
        assert_eq!(
            wake(&format!("{keys}yuq7aw4ke7u4pngi:1;")).as_deref(),
            Some("key:yuq7aw4ke7u4pngi")
        );
        assert_eq!(wake("settings/self"), None);
    }

    #[test]
    fn content_arriving_late_still_wakes_a_re_read() {
        // The gotcha this exists for: iroh-blobs downloads a value AFTER its entry
        // syncs, so a reader woken only by insert-remote finds the manifest present and
        // unreadable — and then never looks again. Both content events have to count.
        assert!(is_remote_arrival(&LiveEvent::PendingContentReady));
        assert!(is_remote_arrival(&LiveEvent::ContentReady {
            hash: iroh_blobs::Hash::from([7u8; 32]),
        }));
    }

    /// An entry carrying `key`, as a remote arrival would.
    fn arrival(key: &str) -> LiveEvent {
        let id = iroh_docs::sync::RecordIdentifier::new(
            iroh_docs::NamespaceId::from(&[1u8; 32]),
            iroh_docs::AuthorId::from(&[2u8; 32]),
            key,
        );
        // A non-empty length: `Record::new` insists a zero-length record carry the hash
        // of the empty range, and the length is nothing to do with what's under test.
        let record = iroh_docs::sync::Record::new(iroh_blobs::Hash::from([3u8; 32]), 1, 0);
        LiveEvent::InsertRemote {
            from: iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap(),
            entry: iroh_docs::sync::Entry::new(id, record),
            content_status: iroh_docs::ContentStatus::Complete,
        }
    }

    #[test]
    fn a_published_conversation_routes_to_its_subject() {
        // Its own collection beside the counts, so a row that wants a number reads a small
        // entry and only opening a post pulls the words.
        assert!(matches!(
            named("conversation/abc"),
            Some(Named::Conversation("abc"))
        ));
        assert!(matches!(named("engagement/abc"), Some(Named::Tally("abc"))));
        assert!(named("thread/chan:abc").is_none());
        assert!(named("tally/chan:abc").is_none());
    }

    #[test]
    fn a_published_tally_routes_to_its_subject() {
        // The routing that keeps the pump linear: an author folding fifty subjects emits
        // fifty events, and answering each with a full scan of the replica would be
        // quadratic in the channel's own size.
        assert_eq!(tally_subject("engagement/abc"), Some("abc"));
        // The manifest shares the keyspace, and reading it as a tally would leave the one
        // record this loop existed to push unwritten.
        let manifest = String::from_utf8(manifest_key()).unwrap();
        assert_eq!(tally_subject(&manifest), None);
        // A near-miss: our own cache lives under a different collection, and the channel
        // replica never holds one.
        assert_eq!(tally_subject("tally/chan:abc"), None);
    }

    #[test]
    fn an_arrival_names_its_key_but_content_does_not() {
        // Why the pending set exists. An entry can land before the value it points at is
        // downloadable, and the event that says the value arrived carries a hash rather
        // than a key — so a subject caught mid-download has nothing to route on, and
        // something has to remember it.
        assert_eq!(
            arrival_key(&arrival("engagement/abc")).as_deref(),
            Some("engagement/abc")
        );
        assert_eq!(arrival_key(&LiveEvent::PendingContentReady), None);
        assert_eq!(
            arrival_key(&LiveEvent::ContentReady {
                hash: iroh_blobs::Hash::from([7u8; 32]),
            }),
            None
        );
    }

    #[test]
    fn a_peer_appearing_is_not_something_arriving() {
        // Swarm membership changes say who we're talking to, not that a manifest
        // moved. Re-reading on them would be work for nothing on every neighbour churn.
        let peer = iroh::PublicKey::from_bytes(&[0u8; 32]).unwrap();
        assert!(!is_remote_arrival(&LiveEvent::NeighborUp(peer)));
        assert!(!is_remote_arrival(&LiveEvent::NeighborDown(peer)));
    }
}
