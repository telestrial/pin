//! The /hey inbox knock — Pin's one PUSH primitive, served over iroh.
//!
//! iroh-docs' own sync protocol (range-based set reconciliation + live-sync over
//! gossip, on its own ALPNs) covers reads. What ALPN `pin-keeper/0` carries is the
//! thing sync can't: a peer telling us it did something about us. Everything else in
//! the system is pull-shaped — a crawl finds what people in your graph endorsed — and a
//! knock is how someone OUTSIDE that graph reaches you at all.
//!
//! **The knock carries the signed record**, not a pointer to one. Both halves of what
//! atproto calls a strongRef: the record says what was asserted, and it verifies against
//! the actor named on it with no lookup, no packet, and no prior contact, because a
//! `did:dht` IS its ed25519 public key. So a stranger's knock costs a parse and one
//! signature check, and we never fetch them — which is what makes accepting knocks from
//! outside the graph affordable in the first place.
//!
//! **The record travels as opaque JSON.** This crate is a courier: it does not parse an
//! endorsement, so it cannot corrupt one, and a later rung of the ladder (a comment, an
//! access request for a private channel) needs no change here to pass through. The same
//! posture the identity loop takes when it publishes endorsements verbatim.
//!
//! **The reply is empty, and it means custody.** A knock rides one bidirectional stream:
//! the dialer writes and finishes, and the receiver reads and closes its side without
//! writing a byte — but only if it parked the knock. If it did not, it RESETS the stream,
//! so the sender's read fails. Acknowledged means we have it and the sender is done;
//! anything else means draw no conclusion and come back.
//!
//! It was unidirectional first, and that was wrong twice over. `finish()` closes the LOCAL
//! side of a stream and says nothing about the peer having read anything, so a sender that
//! finished and immediately closed the connection tore the stream down underneath the
//! receiver's read — knocks counted as delivered that never arrived. Making it
//! bidirectional fixed the tear-down and left the second half: the reply acknowledged
//! unconditionally, so a knock dropped for a full inbox was reported as landed and never
//! retried. Out-of-graph engagement has no other route, so that is a count permanently
//! short.
//!
//! Refusal is deliberately indistinguishable from unreachability — a reset reads the same
//! as an offline node, a bad network, or a relay dropping the connection. So withholding
//! the ack is the backpressure signal, and it is the hook a sanction would hang on without
//! introducing any state a prober could observe. What the original silence was protecting
//! survives: the reply carries no bytes, and it is decided before anything is verified
//! (that is the reconcile loop's job, minutes later), so it reveals nothing about whether a
//! signature checked, whether the subject was ours, or whether a count moved. The only
//! thing a sender learns is whether we took the frame, which is the only thing it needs.
//!
//! Accepting-and-parking is deliberately the whole job. The reconcile loop is what
//! drains the inbox — verify the signature, match the subject against what this identity
//! publishes, fold it into a count. Store-and-forward retry lives on the sender, so the
//! inbox tolerates an offline receiver.
//!
//! **`get` is the other verb: a peer asking for something this instance published.** One
//! target, a pointer — a pkarr key this process signed — answered with the signed packet
//! and, when held, the sealed object it names: the DHT lookup and the Sia download a
//! reader would otherwise make, from somebody who has both in hand. Everything the reply
//! carries verifies on its own, the packet against its key and the object against its
//! author, so who served it does not matter. This crate does not decide what is served:
//! it hands each request, with the requester's node id, to whoever holds the state, and
//! writes back what it is given. **Anything not served is a reset** — not held, not
//! allowed, a full queue — which is indistinguishable from a node that is not there, so a
//! requester learns nothing from a refusal and falls back to the DHT and Sia.
//!
//! **Every instance that's up serves this**, browser tab or desktop. A tab has no
//! listening socket, so inbound arrives over the relay it already holds rather than
//! a direct path, but it answers the same protocol — hence one shared crate instead
//! of a native copy and a wasm copy that could drift apart.

pub mod relays;
pub mod trace_log;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use iroh::endpoint::{Connection, VarInt};
use iroh::protocol::{AcceptError, ProtocolHandler};
use serde::{Deserialize, Serialize};

pub const ALPN: &[u8] = b"pin-keeper/0";

/// Per-frame read cap. A knock is one signed record — a few hundred bytes — so this is
/// generous, and it is a read bound rather than an allocation.
pub const MAX_FRAME: usize = 64 * 1024;

/// How many knocks may be parked at once.
///
/// The inbox is in memory, so it needs a ceiling: without one a peer could grow it until
/// the process dies. When it is full a knock is DROPPED rather than evicting an older one
/// — a flooder should not be able to push real knocks out — and the stream is refused
/// rather than acknowledged, so the sender keeps it outstanding and comes back once the
/// drain has made room.
pub const MAX_INBOX: usize = 1024;

/// The largest `get` reply written or read. A manifest carries the full text of every post
/// in its channel, so this is a bound on what one channel may grow to before pagination,
/// not an estimate of a typical reply.
pub const MAX_REPLY: usize = 4 * 1024 * 1024;

/// How many `get` requests may wait on the serve loop at once. Past it a request is reset,
/// as a full inbox resets a knock. Abuse is noted rather than handled: this bounds memory,
/// it is not a rate limit.
pub const MAX_GETS_IN_FLIGHT: usize = 64;

/// Sent when a knock is refused, to reset the stream rather than close it cleanly.
///
/// The code itself is never read: a sender only needs its read to fail, and reading a
/// reason out of a refusal would be a response frame by another name.
const REFUSED: VarInt = VarInt::from_u32(1);

#[derive(Serialize, Deserialize)]
struct Request {
    verb: String,
    /// `hey`: the signed record, exactly as its author wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    record: Option<serde_json::Value>,
    /// `get`: what is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<Target>,
}

/// What a `get` asks for: one pointer by its z-base32 pkarr key, or the signed packets the
/// server holds for several identities. Exactly one of the two.
#[derive(Serialize, Deserialize)]
struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pointer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    packets: Option<Vec<String>>,
}

/// What a `get` asks for, as the serve loop is handed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// A pointer, by the pkarr key the requester spelled.
    Pointer(String),
    /// The signed packets held for these identities, as the requester spelled them — what
    /// the server has read of them, handed on as a way to reach them.
    Packets(Vec<String>),
}

/// A `get` waiting for whoever holds the state to answer it.
#[derive(Debug)]
pub struct GetRequest {
    /// What is asked for.
    pub ask: Ask,
    /// Who asked: the node id the connection authenticated, from its TLS handshake. Not a
    /// claim the requester made — the one thing about them this side knows for certain.
    pub requester: iroh::EndpointId,
    reply: async_channel::Sender<Option<Vec<u8>>>,
}

impl GetRequest {
    /// Answer it: the reply's bytes, or `None` to refuse. Dropping it unanswered refuses
    /// too, so a serve loop that fails cannot leave a requester waiting.
    pub fn answer(self, reply: Option<Vec<u8>>) {
        let _ = self.reply.try_send(reply);
    }
}

/// The handler's side of the `get` queue: where requests are put.
#[derive(Debug, Clone)]
pub struct GetService {
    queue: async_channel::Sender<GetRequest>,
}

/// The serve loop's side of the `get` queue: where requests are taken.
#[derive(Debug, Clone)]
pub struct GetRequests {
    queue: async_channel::Receiver<GetRequest>,
}

impl GetRequests {
    /// The next request, or `None` once every handler is gone.
    pub async fn next(&self) -> Option<GetRequest> {
        self.queue.recv().await.ok()
    }
}

/// A fresh `get` queue: the half the handler is given and the half the serve loop reads.
///
/// A queue rather than a callback, because what answers a request reads a doc, and a
/// browser's doc reads are not `Send` where the handler's future has to be.
pub fn new_get_queue() -> (GetService, GetRequests) {
    let (queue, taken) = async_channel::bounded(MAX_GETS_IN_FLIGHT);
    (GetService { queue }, GetRequests { queue: taken })
}

/// What a `get` for a pointer returns: the signed packet in pkarr's relay form, and the
/// sealed object it names when the server holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointerReply {
    pub packet: Vec<u8>,
    pub object: Option<Vec<u8>>,
}

/// A pointer reply as bytes: the packet's length as two big-endian bytes, the packet, then
/// the object if there is one. A packet is under a kilobyte, so two bytes always hold it.
/// `None` when the reply would exceed [`MAX_REPLY`].
pub fn encode_pointer_reply(reply: &PointerReply) -> Option<Vec<u8>> {
    let len = u16::try_from(reply.packet.len()).ok()?;
    let object = reply.object.as_deref().unwrap_or_default();
    let mut out = Vec::with_capacity(2 + reply.packet.len() + object.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&reply.packet);
    out.extend_from_slice(object);
    (out.len() <= MAX_REPLY).then_some(out)
}

/// Read a pointer reply back, or `None` when it is not one.
pub fn decode_pointer_reply(bytes: &[u8]) -> Option<PointerReply> {
    let (len, rest) = bytes.split_first_chunk::<2>()?;
    let len = u16::from_be_bytes(*len) as usize;
    if len == 0 || rest.len() < len {
        return None;
    }
    let (packet, object) = rest.split_at(len);
    Some(PointerReply {
        packet: packet.to_vec(),
        object: (!object.is_empty()).then(|| object.to_vec()),
    })
}

/// The request frame for a `get` of a pointer.
pub fn get_request(pointer: &str) -> Vec<u8> {
    serde_json::to_vec(&Request {
        verb: "get".to_string(),
        record: None,
        target: Some(Target {
            pointer: Some(pointer.to_string()),
            packets: None,
        }),
    })
    .unwrap_or_default()
}

/// The request frame for a `get` of the packets held for some identities.
pub fn packets_request(dids: &[String]) -> Vec<u8> {
    serde_json::to_vec(&Request {
        verb: "get".to_string(),
        record: None,
        target: Some(Target {
            pointer: None,
            packets: Some(dids.to_vec()),
        }),
    })
    .unwrap_or_default()
}

/// `dids` split into the fewest packets requests, in order, that each fit [`MAX_FRAME`] —
/// the bound the server reads a request under, and the only bound on how many identities one
/// ask may name. A did too long to fit a frame on its own is left out, since no request
/// could carry it.
///
/// The reply cannot be what binds: a frame holds about a thousand dids, and a packet in relay
/// form is at most about a kilobyte, so a full page's reply is near a megabyte against
/// [`MAX_REPLY`]'s four.
pub fn packets_pages(dids: &[String]) -> Vec<Vec<String>> {
    // An empty list's frame, and what each did adds to it: its JSON string, and a comma
    // before every one but the first.
    let base = packets_request(&[]).len();
    let mut pages: Vec<Vec<String>> = Vec::new();
    let mut page: Vec<String> = Vec::new();
    let mut len = base;
    for did in dids {
        let adds = serde_json::to_vec(did)
            .map(|j| j.len())
            .unwrap_or(usize::MAX);
        if base.saturating_add(adds) > MAX_FRAME {
            continue;
        }
        let with = len + adds + usize::from(!page.is_empty());
        if with > MAX_FRAME {
            pages.push(std::mem::take(&mut page));
            len = base;
        }
        len += adds + usize::from(!page.is_empty());
        page.push(did.clone());
    }
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}

/// A packets reply as bytes: for each identity answered, its name as asked (one byte of
/// length, then the name) and its packet in pkarr's relay form (two big-endian bytes of
/// length, then the packet). Identities with no packet held are simply absent. `None` when
/// a name or a packet will not fit its length, or the reply would exceed [`MAX_REPLY`].
pub fn encode_packets_reply(packets: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for (did, packet) in packets {
        let name_len = u8::try_from(did.len()).ok()?;
        let packet_len = u16::try_from(packet.len()).ok()?;
        out.push(name_len);
        out.extend_from_slice(did.as_bytes());
        out.extend_from_slice(&packet_len.to_be_bytes());
        out.extend_from_slice(packet);
    }
    (out.len() <= MAX_REPLY).then_some(out)
}

/// Read a packets reply back, or `None` when it is not one.
pub fn decode_packets_reply(mut bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    while let Some((&name_len, rest)) = bytes.split_first() {
        let name_len = name_len as usize;
        if rest.len() < name_len {
            return None;
        }
        let (name, rest) = rest.split_at(name_len);
        let did = std::str::from_utf8(name).ok()?.to_string();
        let (len, rest) = rest.split_first_chunk::<2>()?;
        let len = u16::from_be_bytes(*len) as usize;
        if rest.len() < len {
            return None;
        }
        let (packet, rest) = rest.split_at(len);
        out.push((did, packet.to_vec()));
        bytes = rest;
    }
    Some(out)
}

/// Ask a connected peer for the packets it holds for some identities. `None` for a refusal,
/// a peer that went away, or a reply that is not one; an empty list when it holds none of
/// them. The packets are NOT verified here; the caller checks each against the identity
/// it was asked for.
pub async fn get_packets(
    connection: &Connection,
    dids: &[String],
) -> Option<Vec<(String, Vec<u8>)>> {
    let (mut send, mut recv) = connection.open_bi().await.ok()?;
    send.write_all(&packets_request(dids)).await.ok()?;
    send.finish().ok()?;
    let bytes = recv.read_to_end(MAX_REPLY).await.ok()?;
    decode_packets_reply(&bytes)
}

/// Ask a connected peer for a pointer. `None` for a refusal, a peer that went away, or a
/// reply that is not one — the same to the caller, who reads the DHT and Sia instead. The
/// reply is NOT verified here; this crate carries bytes and the caller checks them.
pub async fn get_pointer(connection: &Connection, pointer: &str) -> Option<PointerReply> {
    let (mut send, mut recv) = connection.open_bi().await.ok()?;
    send.write_all(&get_request(pointer)).await.ok()?;
    send.finish().ok()?;
    let bytes = recv.read_to_end(MAX_REPLY).await.ok()?;
    decode_pointer_reply(&bytes)
}

/// An inbound knock, parked until the reconcile loop drains it.
///
/// It carries only the record, because the record names its own actor. Repeating that
/// outside it would be two places for one fact and a claim to cross-check — and the copy
/// outside the signature is the one that could lie.
#[derive(Debug, Clone)]
pub struct Knock {
    pub record: serde_json::Value,
}

/// The `hey` inbox: knocks accepted but not yet reconciled. In-memory — a knock lost to
/// a restart is one the sender retries. A std mutex (not tokio), since it is only ever
/// held for a push or a read with no await in between.
///
/// It carries a signal as well as the knocks, so the loop that drains it can wait to be
/// told rather than look on a timer. Without one a knock sits until the reconcile cadence
/// comes round, which is the whole delay between someone liking a post and its author
/// counting it — and a cadence short enough to hide that would be a poll running forever
/// for something that happens rarely.
#[derive(Debug, Clone)]
pub struct HeyInbox {
    parked: Arc<Mutex<Vec<Knock>>>,
    /// Knocks turned away for a full inbox since the last drain.
    ///
    /// Counted because a refusal is otherwise INVISIBLE from both ends. The sender sees a
    /// failed stream, which is what it sees for an offline node or a bad network, and
    /// retries on its own cadence forever. This side recorded nothing at all — so an
    /// instance whose drain cannot keep up with arrivals reads exactly like one nobody is
    /// knocking, which are the two states anybody looking at a log is trying to separate.
    ///
    /// For OUR log and never for a reply. A refusal count in a response frame would be the
    /// inbox-depth oracle the no-reply rule exists to deny — it would tell a flooder
    /// precisely how well the flood is working. Local, this is the opposite: it tells the
    /// person running the node something the protocol deliberately tells nobody else.
    refused: Arc<AtomicUsize>,
    /// Capacity one, and sent with `try_send`. The drain takes everything at once, so one
    /// pending signal says exactly as much as a hundred would; a full channel means a
    /// wake is already owed and dropping the extra loses nothing.
    tell: async_channel::Sender<()>,
    told: async_channel::Receiver<()>,
}

/// A fresh, empty inbox.
pub fn new_inbox() -> HeyInbox {
    let (tell, told) = async_channel::bounded(1);
    HeyInbox {
        parked: Arc::new(Mutex::new(Vec::new())),
        refused: Arc::new(AtomicUsize::new(0)),
        tell,
        told,
    }
}

/// Wait until something is parked.
///
/// Returns immediately when a wake is already owed — including one for a knock the
/// cadence happened to drain first, which costs one extra pass over an empty inbox and
/// nothing else. The alternative, clearing the signal on drain, would race a knock landing
/// between the drain and the clear and lose the wake for it.
///
/// Safe to drop half-finished, which the caller does on every cadence that wins the race:
/// the wake is a queued message rather than an edge, so one that arrives while nobody is
/// waiting stays queued and the next call takes it.
///
/// Never returns if the inbox is dropped, which only happens as the engine goes away: the
/// caller races this against its own cadence, so a dead signal degrades to that cadence
/// rather than stalling.
pub async fn wait(inbox: &HeyInbox) {
    let _ = inbox.told.recv().await;
}

/// How many knocks are parked — what diagnostics report, and what the drain works
/// through.
pub fn queued(inbox: &HeyInbox) -> usize {
    inbox.parked.lock().map(|i| i.len()).unwrap_or(0)
}

/// Take everything parked, leaving the inbox empty.
pub fn drain(inbox: &HeyInbox) -> Vec<Knock> {
    inbox
        .parked
        .lock()
        .map(|mut i| std::mem::take(&mut *i))
        .unwrap_or_default()
}

/// How many knocks were turned away for a full inbox, and reset the count.
///
/// Taken beside {@link drain} rather than read cumulatively, so the number a pass reports
/// covers the same window as the knocks it took. It shares the drain's loss window too: a
/// pass that dies before it reports loses this count as well as its knocks, which is the
/// honest pairing — the alternative is a total that keeps climbing and says nothing
/// about when.
pub fn take_refused(inbox: &HeyInbox) -> usize {
    inbox.refused.swap(0, Ordering::Relaxed)
}

/// Take ONE specific knock back out, and report whether it was there.
///
/// By VALUE, because this crate does not interpret a record and must not start: the caller
/// hands back the exact bytes it put in and this compares two opaque values. That is what
/// lets the self-test inject into the live inbox and then withdraw only its own frame.
///
/// Emptying the inbox instead would be a data loss with a promise attached. The router
/// accepts from the moment it spawns, so a stranger's knock can be parked beside the
/// synthetic one — and the handler ACKNOWLEDGED it, which under `6d39526` means custody:
/// the sender writes a delivery mark and never comes back, and out-of-graph engagement has
/// no second route.
///
/// Removes the FIRST match only, so an identical record knocked by somebody else survives.
pub fn remove(inbox: &HeyInbox, record: &serde_json::Value) -> bool {
    let Ok(mut parked) = inbox.parked.lock() else {
        return false;
    };
    match parked.iter().position(|k| &k.record == record) {
        Some(i) => {
            parked.remove(i);
            true
        }
        None => false,
    }
}

/// Serves the /hey inbox knock over iroh (ALPN `pin-keeper/0`).
#[derive(Debug, Clone)]
pub struct HeyHandler {
    inbox: HeyInbox,
    /// Where `get` requests go. `None` refuses every one.
    gets: Option<GetService>,
}

impl HeyHandler {
    pub fn new(inbox: HeyInbox) -> Self {
        Self { inbox, gets: None }
    }

    /// Serve `get` through this queue as well as taking knocks.
    pub fn with_get(mut self, gets: GetService) -> Self {
        self.gets = Some(gets);
        self
    }

    /// Hand a `get` to the serve loop and wait for its answer: the bytes to write, or
    /// `None` to reset. A frame that is not a `get` is `Err`, for the knock path to take.
    async fn serve_get(
        &self,
        requester: iroh::EndpointId,
        request: &[u8],
    ) -> Result<Option<Vec<u8>>, ()> {
        let Ok(req) = serde_json::from_slice::<Request>(request) else {
            return Err(());
        };
        if req.verb != "get" {
            return Err(());
        }
        let (Some(target), Some(gets)) = (req.target, &self.gets) else {
            return Ok(None);
        };
        let ask = match (target.pointer, target.packets) {
            (Some(pointer), None) => Ask::Pointer(pointer),
            // How many it may name is bounded by the frame it arrived in, which was read
            // under `MAX_FRAME`.
            (None, Some(dids)) if !dids.is_empty() => Ask::Packets(dids),
            _ => return Ok(None),
        };
        let (reply, answer) = async_channel::bounded(1);
        let request = GetRequest {
            ask,
            requester,
            reply,
        };
        if gets.queue.try_send(request).is_err() {
            return Ok(None);
        }
        let bytes = answer.recv().await.ok().flatten();
        Ok(bytes.filter(|b| b.len() <= MAX_REPLY))
    }

    /// Take one request frame. Returns whether it was parked.
    ///
    /// Pure over the inbox, so it is directly testable without a network. The return
    /// value is what the handler answers on: parked is acknowledged, anything else — a
    /// frame we can't read, a full inbox — is refused.
    pub fn accept_knock(&self, request: &[u8]) -> bool {
        let Ok(req) = serde_json::from_slice::<Request>(request) else {
            return false;
        };
        if req.verb != "hey" {
            return false;
        }
        let Some(record) = req.record else {
            return false;
        };
        let Ok(mut parked) = self.inbox.parked.lock() else {
            return false;
        };
        if parked.len() >= MAX_INBOX {
            // Only the full case is counted. The other refusals above are an unreadable
            // frame, a verb we do not serve, or a request carrying no record — none of
            // which is a knock we would have taken, so folding them in would make the
            // number say "we are overloaded" when it means "somebody sent junk".
            self.inbox.refused.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        parked.push(Knock { record });
        // Released before signalling: the waiter is woken to take this lock, and holding
        // it across the wake would hand it a lock we still own.
        drop(parked);
        // Only after a knock is actually parked, so a wake always has something behind it.
        // Full means a wake is already owed, which is as much as this one would say.
        let _ = self.inbox.tell.try_send(());
        true
    }
}

impl ProtocolHandler for HeyHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        // One knock per stream, many streams per connection, until the peer closes.
        loop {
            let (mut send, mut recv) = match connection.accept_bi().await {
                Ok(s) => s,
                // Peer closed the connection: clean end of the session.
                Err(_) => return Ok(()),
            };
            let request = match recv.read_to_end(MAX_FRAME).await {
                Ok(request) => request,
                // Refused like any other frame we will not take. Returning here instead
                // would drop `send`, and dropping a `SendStream` finishes it: the asker
                // would read an empty reply, which is an answer, where a reset is nobody
                // there.
                Err(iroh::endpoint::ReadToEndError::TooLong) => {
                    let _ = recv.stop(REFUSED);
                    let _ = send.reset(REFUSED);
                    continue;
                }
                Err(e) => return Err(AcceptError::from_err(e)),
            };
            // One stream at a time per connection, so a `get` holds up the next stream
            // while it waits. The serve loop answers from memory, which keeps that short.
            if let Ok(served) = self.serve_get(connection.remote_id(), &request).await {
                match served {
                    Some(bytes) => {
                        send.write_all(&bytes)
                            .await
                            .map_err(AcceptError::from_err)?;
                        send.finish().map_err(AcceptError::from_err)?;
                    }
                    None => {
                        let _ = send.reset(REFUSED);
                    }
                }
                continue;
            }
            // Answered on custody alone, and decided here rather than after the drain
            // verifies anything — so the one bit a knocker can read is whether we took
            // the frame, never what we made of it.
            if self.accept_knock(&request) {
                send.finish().map_err(AcceptError::from_err)?;
            } else {
                // Withholding the ack has to be a deliberate act: dropping a `SendStream`
                // finishes it, so omission would still acknowledge. Resetting is what
                // makes the sender's read fail, which is how it knows to keep the knock
                // outstanding and try again.
                let _ = send.reset(REFUSED);
            }
        }
    }
}

/// The request frame a dialer sends for a `hey` knock. Here so a caller doesn't
/// hand-write the JSON and drift from what the handler parses.
pub fn hey_request(record: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&Request {
        verb: "hey".to_string(),
        record: Some(record.clone()),
        target: None,
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> serde_json::Value {
        serde_json::json!({
            "kind": "like",
            "actor": "did:dht:someone",
            "subject": "f4xlljzqxtqpv7ul6ngkyeafusdwqrirpmhochqyjz2hgz3djo6a",
            "version": "bafkreisomething",
            "createdAt": "2026-08-11T12:00:00.000Z",
            "sig": "Zm9vYmFy",
        })
    }

    /// Drive one real knock over one real connection, and report whether the SENDER's
    /// read completed — which is the whole of what it has to go on.
    ///
    /// Two local endpoints with no relay and no discovery, so this needs nothing off the
    /// machine. It is here because the accept path is the one part of this crate a pure
    /// test cannot reach, and whether a refusal reaches the sender is a wire behavior:
    /// dropping a `SendStream` finishes it, so an implementation that meant to withhold
    /// the ack by omission would pass every test above this one.
    fn knock_acknowledged(prefill: usize) -> bool {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let inbox = new_inbox();
            for _ in 0..prefill {
                inbox
                    .parked
                    .lock()
                    .unwrap()
                    .push(Knock { record: record() });
            }

            let server = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let addr = server.addr();
            let router = iroh::protocol::Router::builder(server)
                .accept(ALPN, HeyHandler::new(inbox))
                .spawn();

            let client = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let conn = client.connect(addr, ALPN).await.unwrap();
            let (mut send, mut recv) = conn.open_bi().await.unwrap();
            send.write_all(&hey_request(&record())).await.unwrap();
            send.finish().unwrap();
            let acknowledged = recv.read_to_end(MAX_FRAME).await.is_ok();

            conn.close(0u32.into(), b"bye");
            router.shutdown().await.ok();
            acknowledged
        })
    }

    /// Serve `get` from two real endpoints, answering through a serve loop that knows one
    /// pointer, and return what the CLIENT's raw read gave — bytes, or an error for a reset —
    /// with the node id the serve loop was told and the client's own.
    ///
    /// `fill` queues the queue's capacity of requests unanswered first, and runs no loop.
    fn served(
        pointer: &str,
        fill: bool,
    ) -> (
        Result<Vec<u8>, ()>,
        Option<iroh::EndpointId>,
        iroh::EndpointId,
    ) {
        served_frame(get_request(pointer), fill)
    }

    /// `served`, for any request frame.
    fn served_frame(
        frame: Vec<u8>,
        fill: bool,
    ) -> (
        Result<Vec<u8>, ()>,
        Option<iroh::EndpointId>,
        iroh::EndpointId,
    ) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (service, requests) = new_get_queue();
            let server = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let addr = server.addr();
            let router = iroh::protocol::Router::builder(server)
                .accept(ALPN, HeyHandler::new(new_inbox()).with_get(service.clone()))
                .spawn();

            // Held unanswered to fill the queue: a request still in it is one the loop has
            // not taken, so nothing below takes them.
            let mut held = Vec::new();
            if fill {
                for _ in 0..MAX_GETS_IN_FLIGHT {
                    let (reply, answer) = async_channel::bounded(1);
                    service
                        .queue
                        .try_send(GetRequest {
                            ask: Ask::Pointer("filler".into()),
                            requester: addr.id,
                            reply,
                        })
                        .unwrap();
                    held.push(answer);
                }
            }
            let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
            let seen_by_loop = seen.clone();
            let serve = async move {
                if fill {
                    return std::future::pending::<()>().await;
                }
                while let Some(req) = requests.next().await {
                    *seen_by_loop.lock().unwrap() = Some(req.requester);
                    let reply = match &req.ask {
                        Ask::Pointer(p) if p == "known" => Some(
                            encode_pointer_reply(&PointerReply {
                                packet: b"packet".to_vec(),
                                object: Some(b"object".to_vec()),
                            })
                            .unwrap(),
                        ),
                        Ask::Packets(dids) => encode_packets_reply(
                            &dids
                                .iter()
                                .filter(|d| d.as_str() == "did:dht:held")
                                .map(|d| (d.clone(), b"signed".to_vec()))
                                .collect::<Vec<_>>(),
                        ),
                        Ask::Pointer(_) => None,
                    };
                    req.answer(reply);
                }
            };

            let client = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let client_id = client.id();
            // The raw stream rather than `get_pointer`, which reads a reset and an empty
            // reply alike: on the wire they differ, and only the reset looks like nobody there.
            let ask = async {
                let conn = client.connect(addr, ALPN).await.unwrap();
                let (mut send, mut recv) = conn.open_bi().await.unwrap();
                send.write_all(&frame).await.unwrap();
                send.finish().unwrap();
                let got = recv.read_to_end(MAX_REPLY).await.map_err(|_| ());
                conn.close(0u32.into(), b"bye");
                got
            };
            let got = tokio::select! {
                got = ask => got,
                _ = serve => unreachable!("the serve loop runs until the queue closes"),
            };
            router.shutdown().await.ok();
            drop(held);
            let requester = *seen.lock().unwrap();
            (got, requester, client_id)
        })
    }

    #[test]
    fn a_served_pointer_reaches_the_requester_and_names_who_asked() {
        let (got, requester, client) = served("known", false);
        assert_eq!(
            decode_pointer_reply(&got.expect("served")),
            Some(PointerReply {
                packet: b"packet".to_vec(),
                object: Some(b"object".to_vec()),
            })
        );
        // The node id the connection authenticated, which is what access is decided on.
        assert_eq!(requester, Some(client));
    }

    /// Asked for several identities, the server answers with the packets it holds for
    /// them under the names asked, and leaves the rest out.
    #[test]
    fn packets_held_reach_the_requester_under_the_names_asked() {
        let dids = vec!["did:dht:held".to_string(), "did:dht:other".to_string()];
        let (got, requester, client) = served_frame(packets_request(&dids), false);
        assert_eq!(
            decode_packets_reply(&got.expect("served")),
            Some(vec![("did:dht:held".to_string(), b"signed".to_vec())])
        );
        assert_eq!(requester, Some(client));
    }

    /// An ask the protocol does not allow is refused before the serve loop sees it: none
    /// asked for, more than one frame holds, or a pointer and packets at once.
    #[test]
    fn a_malformed_packets_ask_is_refused_without_asking_the_loop() {
        let too_many: Vec<String> = (0..2_000).map(did).collect();
        assert!(packets_request(&too_many).len() > MAX_FRAME);
        let both = serde_json::to_vec(&serde_json::json!({
            "verb": "get",
            "target": { "pointer": "known", "packets": ["did:dht:held"] },
        }))
        .unwrap();
        for frame in [packets_request(&[]), packets_request(&too_many), both] {
            let (got, requester, _) = served_frame(frame, false);
            assert_eq!(got, Err(()), "refused by a reset");
            assert_eq!(requester, None, "the loop was never asked");
        }
    }

    /// A did:dht-shaped name of the real length, distinct per `i`.
    fn did(i: usize) -> String {
        format!("did:dht:{i:0>52}")
    }

    /// EVERY IDENTITY ASKED ABOUT IS ON SOME PAGE, IN ORDER, AND EVERY PAGE FITS A FRAME.
    ///
    /// The frame is the only bound on an ask, so the pages are cut by it: enough dids for
    /// several frames come back as the fewest pages that hold them — each page full but for
    /// the last, since one more did would not have fit. A did no frame could carry is the
    /// only one left out.
    #[test]
    fn packets_pages_cover_every_did_within_the_frame() {
        let dids: Vec<String> = (0..3_000).map(did).collect();
        let pages = packets_pages(&dids);
        assert!(
            pages.len() > 1,
            "three thousand dids are more than one frame"
        );
        assert_eq!(pages.concat(), dids, "every did, once, in order");
        for (i, page) in pages.iter().enumerate() {
            assert!(packets_request(page).len() <= MAX_FRAME);
            if i + 1 < pages.len() {
                let mut one_more = page.clone();
                one_more.push(pages[i + 1][0].clone());
                assert!(
                    packets_request(&one_more).len() > MAX_FRAME,
                    "page {i} could have held the next did"
                );
            }
        }

        assert!(packets_pages(&[]).is_empty());
        let huge = "x".repeat(MAX_FRAME);
        assert_eq!(
            packets_pages(&[did(0), huge, did(1)]),
            vec![vec![did(0), did(1)]]
        );
    }

    #[test]
    fn a_packets_reply_round_trips_and_a_truncated_one_does_not() {
        let packets = vec![
            ("did:dht:a".to_string(), b"one".to_vec()),
            ("did:dht:b".to_string(), vec![7u8; 900]),
        ];
        let bytes = encode_packets_reply(&packets).unwrap();
        assert_eq!(decode_packets_reply(&bytes), Some(packets));
        assert_eq!(decode_packets_reply(&bytes[..bytes.len() - 1]), None);
        assert_eq!(
            decode_packets_reply(&[]),
            Some(Vec::new()),
            "an empty reply is none held"
        );
    }

    #[test]
    fn a_pointer_not_served_reaches_the_requester_as_nothing() {
        let (got, requester, _) = served("unknown", false);
        assert_eq!(
            got,
            Err(()),
            "refused by a reset, as a node that is not there"
        );
        assert!(requester.is_some(), "the loop was asked, and refused");
    }

    #[test]
    fn a_full_queue_refuses_without_asking_the_loop() {
        let (got, requester, _) = served("known", true);
        assert_eq!(got, Err(()), "refused by a reset");
        assert_eq!(requester, None);
    }

    #[test]
    fn a_handler_with_no_serve_loop_refuses_a_get_and_still_takes_knocks() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let server = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let addr = server.addr();
            let inbox = new_inbox();
            let router = iroh::protocol::Router::builder(server)
                .accept(ALPN, HeyHandler::new(inbox.clone()))
                .spawn();
            let client = iroh::Endpoint::bind(iroh::endpoint::presets::Minimal)
                .await
                .unwrap();
            let conn = client.connect(addr, ALPN).await.unwrap();
            assert_eq!(get_pointer(&conn, "known").await, None);

            // The same connection carries a knock after the refused get.
            let (mut send, mut recv) = conn.open_bi().await.unwrap();
            send.write_all(&hey_request(&record())).await.unwrap();
            send.finish().unwrap();
            assert!(recv.read_to_end(MAX_FRAME).await.is_ok());
            assert_eq!(queued(&inbox), 1);
            conn.close(0u32.into(), b"bye");
            router.shutdown().await.ok();
        });
    }

    #[test]
    fn a_pointer_reply_round_trips_with_and_without_an_object() {
        for object in [Some(b"sealed object".to_vec()), None] {
            let reply = PointerReply {
                packet: vec![7u8; 600],
                object,
            };
            let bytes = encode_pointer_reply(&reply).unwrap();
            assert_eq!(decode_pointer_reply(&bytes), Some(reply));
        }
        assert_eq!(
            decode_pointer_reply(&[0, 0]),
            None,
            "an empty packet is no reply"
        );
        assert_eq!(
            decode_pointer_reply(&[0, 9, 1, 2]),
            None,
            "a truncated one neither"
        );
        let too_big = PointerReply {
            packet: vec![1],
            object: Some(vec![0u8; MAX_REPLY]),
        };
        assert_eq!(encode_pointer_reply(&too_big), None);
    }

    #[test]
    fn a_parked_knock_is_acknowledged() {
        assert!(knock_acknowledged(0));
    }

    #[test]
    fn a_knock_refused_for_a_full_inbox_reaches_the_sender_as_a_failure() {
        // The one that matters: acknowledging this would have the sender record it as
        // delivered and never come back, and out-of-graph engagement has no second route.
        assert!(!knock_acknowledged(MAX_INBOX));
    }

    #[test]
    fn a_knock_parks_the_record_it_carried() {
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(handler.accept_knock(&hey_request(&record())));
        assert_eq!(queued(&inbox), 1);
        assert_eq!(inbox.parked.lock().unwrap()[0].record, record());
    }

    #[test]
    fn parking_a_knock_owes_the_drain_a_wake() {
        // What `wait` returns on, checked without a runtime: `try_recv` reads the same
        // queued message. Without it a knock waits out the reconcile cadence, which is the
        // last stretch of delay between a like and its author counting it.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(inbox.told.try_recv().is_err(), "nothing owed yet");

        assert!(handler.accept_knock(&hey_request(&record())));
        assert!(inbox.told.try_recv().is_ok(), "a wake is owed");
        assert!(inbox.told.try_recv().is_err(), "and only one");
    }

    #[test]
    fn a_refused_knock_owes_nothing() {
        // Signalling before the park would wake the drain over an empty inbox for
        // anything a stranger sends, parseable or not — a way to make us work that costs
        // the sender a malformed frame.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(!handler.accept_knock(b"not json"));
        assert!(!handler.accept_knock(&hey_request(&serde_json::json!(null))));
        assert!(inbox.told.try_recv().is_err());
    }

    #[test]
    fn a_second_knock_needs_no_second_wake() {
        // Capacity one on purpose: the drain takes everything at once, so a full channel
        // means a wake is already owed and the extra says nothing. What must not happen is
        // the send blocking or the knock being refused because of it.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(handler.accept_knock(&hey_request(&record())));
        assert!(handler.accept_knock(&hey_request(&record())));
        assert_eq!(queued(&inbox), 2);
    }

    #[test]
    fn a_record_survives_the_wire_verbatim() {
        // The signature is checked against fields read off this record, so anything the
        // frame did to it on the way through would be a knock that can never verify.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        handler.accept_knock(&hey_request(&record()));
        let parked = inbox.parked.lock().unwrap()[0].record.clone();
        assert_eq!(
            serde_json::to_string(&parked).unwrap(),
            serde_json::to_string(&record()).unwrap()
        );
    }

    #[test]
    fn a_knock_with_no_record_parks_nothing() {
        // A knock used to be a pointer, and a pointer without a record is what this
        // protocol no longer accepts: there is nothing to verify and nothing to count.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(!handler.accept_knock(br#"{"verb":"hey"}"#));
        assert_eq!(queued(&inbox), 0);
    }

    #[test]
    fn an_unknown_verb_or_unparseable_frame_parks_nothing() {
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        assert!(!handler.accept_knock(br#"{"verb":"nope","record":{}}"#));
        assert!(!handler.accept_knock(b"not json"));
        assert_eq!(queued(&inbox), 0);
    }

    #[test]
    fn a_full_inbox_refuses_rather_than_growing() {
        // Nothing drains it yet and there is no reply to signal backpressure, so the
        // ceiling is what stops a peer growing it until the process dies.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        let frame = hey_request(&record());
        for _ in 0..MAX_INBOX {
            assert!(handler.accept_knock(&frame));
        }
        assert!(!handler.accept_knock(&frame));
        assert_eq!(queued(&inbox), MAX_INBOX);
    }

    #[test]
    fn a_refusal_is_counted_and_the_count_is_taken_not_read() {
        // The whole point of the counter: a refused knock was otherwise invisible from both
        // ends. Taken rather than read, so a pass reports the window it drained rather than
        // a total that climbs forever and says nothing about when.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        let frame = hey_request(&record());
        for _ in 0..MAX_INBOX {
            handler.accept_knock(&frame);
        }
        assert_eq!(take_refused(&inbox), 0, "a parked knock is not a refusal");

        handler.accept_knock(&frame);
        handler.accept_knock(&frame);
        assert_eq!(take_refused(&inbox), 2);
        assert_eq!(take_refused(&inbox), 0, "taking it leaves nothing behind");
    }

    #[test]
    fn junk_is_not_counted_as_a_refusal() {
        // The other ways `accept_knock` answers false are an unreadable frame, a verb we do
        // not serve, and a request carrying no record. None is a knock that would have been
        // taken, so counting them would make the number read "we are overloaded" when it
        // means "somebody sent garbage" — and those want opposite responses.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());

        assert!(!handler.accept_knock(b"not json at all"));
        assert!(!handler.accept_knock(&hey_request(&record())[..4]));
        assert!(!handler.accept_knock(br#"{"verb":"audit","record":{}}"#));
        assert!(!handler.accept_knock(br#"{"verb":"hey"}"#));

        assert_eq!(take_refused(&inbox), 0);
        assert_eq!(queued(&inbox), 0, "and none of it was parked either");
    }

    #[test]
    fn a_full_inbox_keeps_the_knocks_it_already_has() {
        // Dropping the NEWEST rather than evicting the oldest, so a flooder cannot push
        // real knocks out of a full inbox.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        let mut first = record();
        first["sig"] = serde_json::Value::String("first".into());
        handler.accept_knock(&hey_request(&first));
        for _ in 1..MAX_INBOX {
            handler.accept_knock(&hey_request(&record()));
        }
        handler.accept_knock(&hey_request(&record()));
        assert_eq!(inbox.parked.lock().unwrap()[0].record["sig"], "first");
    }

    #[test]
    fn draining_takes_everything_and_leaves_the_inbox_empty() {
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        handler.accept_knock(&hey_request(&record()));
        handler.accept_knock(&hey_request(&record()));
        assert_eq!(drain(&inbox).len(), 2);
        assert_eq!(queued(&inbox), 0);
    }

    /// A record nobody in these tests is the author of, for standing beside the one under
    /// removal.
    fn other_record() -> serde_json::Value {
        let mut r = record();
        r["actor"] = serde_json::json!("did:dht:somebody-else");
        r
    }

    #[test]
    fn remove_takes_back_one_knock_and_leaves_the_rest() {
        // The whole point: the self-test injects into the LIVE inbox, and the router has
        // been accepting since it spawned. A stranger's knock parked in that window was
        // acknowledged, so it is held in custody and must survive.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        handler.accept_knock(&hey_request(&other_record()));
        handler.accept_knock(&hey_request(&record()));

        assert!(remove(&inbox, &record()));

        assert_eq!(queued(&inbox), 1);
        assert_eq!(inbox.parked.lock().unwrap()[0].record, other_record());
    }

    #[test]
    fn remove_is_a_no_op_when_the_knock_has_already_been_drained() {
        // The ordinary case on a live node: the engagement pass usually wins the race to
        // the synthetic knock, so by the time the self-test withdraws it there is nothing
        // there. Reported rather than silent, but not an error.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        handler.accept_knock(&hey_request(&record()));
        drain(&inbox);

        assert!(!remove(&inbox, &record()));
        assert_eq!(queued(&inbox), 0);
    }

    #[test]
    fn remove_takes_only_one_of_two_identical_records() {
        // Two parties cannot in practice send byte-identical signed records, but the rule
        // is what keeps this a withdrawal of what YOU put in rather than a filter: take
        // one, leave one.
        let inbox = new_inbox();
        let handler = HeyHandler::new(inbox.clone());
        handler.accept_knock(&hey_request(&record()));
        handler.accept_knock(&hey_request(&record()));

        assert!(remove(&inbox, &record()));

        assert_eq!(queued(&inbox), 1);
    }
}
