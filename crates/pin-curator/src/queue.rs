//! The resolution queue: everybody this identity wants read goes in, and a reader beside the
//! discovery loop reads them, as many at once as the process's DHT allowance leaves room for.
//!
//! **A read is a server read.** Reading somebody reads their directory and then every
//! channel it names that is readable from here — its manifest and its conversations —
//! writing each channel's sighting and queueing everybody any of it names: who they follow,
//! the authors of what they endorse, the authors their channels repost, everybody mentioned,
//! everybody who commented. So each read hands the queue its next reads, and the crawl goes
//! as far as references reach.
//!
//! A queue rather than a loop that wakes: nothing here waits out a cadence. Whoever is asked
//! for is read as soon as a slot is free, and the reader drains until nothing is left.
//!
//! **The order, when more is asked for than can be read at once** — scheduling, never a lens:
//! it is never shown to anyone, never ranks people by anything they did, and everything asked
//! for is read eventually. Highest first:
//!
//! 1. [`Priority::First`] — what something here is waiting on now: a standing member of this
//!    identity's own channels, whose devices `get` cannot tell from a stranger's until their
//!    reach is held.
//! 2. [`Priority::Hinted`] — somebody another instance just handed us a signed packet for.
//!    The hint is a cheap direct read now and is held in memory only, so it will not stay
//!    cheap: this is a cost term, not a judgement of the person.
//! 3. [`Priority::Seen`] — named by something this identity looked at.
//! 4. [`Priority::Graph`] — reached through follows, nearest first, then the most-pointed-at
//!    (a landmark many held records name), then first asked.
//! 5. [`Priority::Refresh`] — somebody already held, read again to keep them current. Last,
//!    so keeping the known network true never delays widening it. Oldest first, which is the
//!    order the asker puts them in.
//!
//! Within a tier, first asked is first read.
//!
//! **What a read's outcome does.** Only a read that found them writes anything (the crawl's
//! one writer, `directory/<did>`). Neither of the others writes anything negative — no
//! withdrawal, no forgetting — they only decide when to try again:
//!
//! - **Unknown** (nobody answered, or the directory would not download) is usually our
//!   network or theirs and passes: retried after [`UNKNOWN_FIRST`], doubling to
//!   [`UNKNOWN_MOST`].
//! - **Absent** (somebody answered and they publish nothing) is usually somebody offline
//!   long enough for their record to lapse: retried after [`ABSENT_AGAIN`].
//!
//! Memory only. What is outstanding is derivable from the doc — the next discovery pass puts
//! it back — so a queue lost with its process costs a pass and nothing else, and a restart
//! retries everybody once.
//!
//! Only this identity's own commands and passes put anybody here. A knock never does, so a
//! stranger cannot spend our reads.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use n0_future::time::Instant;
use n0_future::StreamExt;

use crate::discover::{read_person_reporting, DiscoverContext, Visit};
use crate::sightings::read_channels;

/// Why somebody is to be read, which decides when. See the module doc for the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    First,
    Hinted,
    Seen,
    Graph { distance: u32, references: usize },
    Refresh,
}

impl Priority {
    /// The sort key: tier, then nearest, then most-pointed-at. First-asked breaks the rest.
    fn key(self) -> (u8, u32, Reverse<usize>) {
        match self {
            Priority::First => (0, 0, Reverse(0)),
            Priority::Hinted => (1, 0, Reverse(0)),
            Priority::Seen => (2, 0, Reverse(0)),
            Priority::Graph {
                distance,
                references,
            } => (3, distance, Reverse(references)),
            Priority::Refresh => (4, 0, Reverse(0)),
        }
    }
}

/// How long after an Unknown somebody is tried again the first time. PROVISIONAL: a minute
/// is long enough for a dropped relay or a gateway briefly full to recover, and short enough
/// that somebody whose read failed by bad luck is not left behind.
pub(crate) const UNKNOWN_FIRST: Duration = Duration::from_secs(60);

/// The longest wait after repeated Unknowns. PROVISIONAL: half an hour keeps somebody
/// unreachable for a while costing two tries an hour.
pub(crate) const UNKNOWN_MOST: Duration = Duration::from_secs(30 * 60);

/// How long after an Absent somebody is tried again. Two hours is how long a Mainline record
/// lives once nobody republishes it, so somebody offline long enough to have lapsed has had
/// that long to come back. PROVISIONAL beyond that.
pub(crate) const ABSENT_AGAIN: Duration = Duration::from_secs(2 * 60 * 60);

/// DHT slots this queue leaves free for reads a screen is waiting on, which go straight to
/// the network rather than through here. PROVISIONAL: a page landing reads a person and a
/// handful of their channels.
const KEPT_FOR_SCREENS: usize = 4;

/// What one read came back with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Read,
    Absent,
    Unknown,
}

/// The queue. Cloned into whatever may ask; every clone is the same queue.
#[derive(Clone)]
pub struct ResolutionQueue {
    state: Arc<Mutex<State>>,
    arrived: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Default for ResolutionQueue {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            arrived: async_channel::bounded(1),
        }
    }
}

/// The sort key a waiting did is filed under.
type Key = (u8, u32, Reverse<usize>, u64);

#[derive(Default)]
struct State {
    /// Ready to be read, best first.
    ready: BTreeMap<Key, String>,
    /// Waiting out a retry, soonest first.
    later: BTreeMap<(Instant, u64), String>,
    /// Every did here, and where it is.
    dids: BTreeMap<String, Place>,
    /// Hands out first-asked order.
    next_seq: u64,
    /// What this window's reads came back with, for the log.
    window: Window,
    /// When each did was last read and found, so a refresh goes to whoever has waited
    /// longest. Memory only: after a restart nobody has been read, so the first refresh
    /// round goes in the order it was asked for.
    read_at: BTreeMap<String, Instant>,
}

#[derive(Debug, Clone, Copy)]
enum Place {
    Ready {
        key: Key,
        unknown_wait: Duration,
    },
    Later {
        at: (Instant, u64),
        priority: Priority,
        unknown_wait: Duration,
    },
    Reading {
        priority: Priority,
        unknown_wait: Duration,
    },
}

#[derive(Default)]
struct Window {
    read: usize,
    /// Of `read`, how many were confirmed by an unmoved pointer, with no download.
    unchanged: usize,
    /// Channels read down in the people read, whether or not anything had moved.
    channels: usize,
    absent: usize,
    unknown: usize,
    started: Option<Instant>,
}

/// How long a window runs before it is logged.
const REPORT_EVERY: Duration = Duration::from_secs(60);

impl State {
    fn seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Ask for `did`. Somebody already here keeps their place unless this asks sooner, which
    /// moves them up; somebody being read is left to the read already coming.
    fn add(&mut self, did: &str, priority: Priority) -> bool {
        match self.dids.get(did).copied() {
            None => {
                let seq = self.seq();
                let key = with_seq(priority, seq);
                self.ready.insert(key, did.to_string());
                self.dids.insert(
                    did.to_string(),
                    Place::Ready {
                        key,
                        unknown_wait: Duration::ZERO,
                    },
                );
                true
            }
            Some(Place::Ready { key, unknown_wait }) => {
                let (t, d, r) = priority.key();
                if (t, d, r) < (key.0, key.1, key.2) {
                    self.ready.remove(&key);
                    let better = (t, d, r, key.3);
                    self.ready.insert(better, did.to_string());
                    self.dids.insert(
                        did.to_string(),
                        Place::Ready {
                            key: better,
                            unknown_wait,
                        },
                    );
                    return true;
                }
                false
            }
            Some(Place::Later {
                at,
                priority: held,
                unknown_wait,
            }) => {
                // Waiting out a retry keeps waiting: asking again is not new evidence they
                // will answer. It only remembers the sooner reason for when they do.
                if priority.key() < held.key() {
                    self.dids.insert(
                        did.to_string(),
                        Place::Later {
                            at,
                            priority,
                            unknown_wait,
                        },
                    );
                }
                false
            }
            Some(Place::Reading { .. }) => false,
        }
    }

    /// The best did ready at `now`, marked as being read.
    fn take(&mut self, now: Instant) -> Option<String> {
        while let Some((&at, _)) = self.later.first_key_value() {
            if at.0 > now {
                break;
            }
            let did = self.later.remove(&at).expect("first key");
            let Some(Place::Later {
                priority,
                unknown_wait,
                ..
            }) = self.dids.get(&did).copied()
            else {
                continue;
            };
            let seq = self.seq();
            let key = with_seq(priority, seq);
            self.ready.insert(key, did.clone());
            self.dids.insert(did, Place::Ready { key, unknown_wait });
        }
        let (key, did) = self.ready.pop_first()?;
        let unknown_wait = match self.dids.get(&did) {
            Some(Place::Ready { unknown_wait, .. }) => *unknown_wait,
            _ => Duration::ZERO,
        };
        let priority = priority_of(key);
        self.dids.insert(
            did.clone(),
            Place::Reading {
                priority,
                unknown_wait,
            },
        );
        Some(did)
    }

    /// What reading `did` came back with at `now`: the outcome, whether their pointer had not
    /// moved, and how many of their channels were read.
    fn done(
        &mut self,
        did: &str,
        outcome: Outcome,
        unchanged: bool,
        channels: usize,
        now: Instant,
    ) {
        let Some(Place::Reading {
            priority,
            unknown_wait,
        }) = self.dids.get(did).copied()
        else {
            return;
        };
        let window = &mut self.window;
        window.started.get_or_insert(now);
        window.channels += channels;
        window.unchanged += usize::from(unchanged);
        let wait = match outcome {
            Outcome::Read => {
                window.read += 1;
                self.dids.remove(did);
                self.read_at.insert(did.to_string(), now);
                return;
            }
            Outcome::Absent => {
                window.absent += 1;
                (ABSENT_AGAIN, unknown_wait)
            }
            Outcome::Unknown => {
                window.unknown += 1;
                let next = if unknown_wait.is_zero() {
                    UNKNOWN_FIRST
                } else {
                    (unknown_wait * 2).min(UNKNOWN_MOST)
                };
                (next, next)
            }
        };
        let seq = self.seq();
        let at = (now + wait.0, seq);
        self.later.insert(at, did.to_string());
        self.dids.insert(
            did.to_string(),
            Place::Later {
                at,
                priority,
                unknown_wait: wait.1,
            },
        );
    }

    /// When the soonest retry comes due.
    fn next_due(&self) -> Option<Instant> {
        self.later.first_key_value().map(|(at, _)| at.0)
    }

    /// The window's line when it has run its course at `now`, or when the queue has just gone
    /// idle — nothing being read and nothing ready — so a lone read is reported rather than
    /// held until a later one; and a fresh window.
    fn report(&mut self, now: Instant, reading: usize) -> Option<String> {
        let started = self.window.started?;
        let idle = reading == 0 && self.ready.is_empty();
        if !idle && now.duration_since(started) < REPORT_EVERY {
            return None;
        }
        let w = std::mem::take(&mut self.window);
        Some(format!(
            "curator queue: last {}s read {} ({} unchanged, channels {}), absent {}, unknown {}; ready {}, retrying later {}, reading {}",
            now.duration_since(started).as_secs(),
            w.read,
            w.unchanged,
            w.channels,
            w.absent,
            w.unknown,
            self.ready.len(),
            self.later.len(),
            reading,
        ))
    }
}

fn with_seq(priority: Priority, seq: u64) -> Key {
    let (t, d, r) = priority.key();
    (t, d, r, seq)
}

fn priority_of(key: Key) -> Priority {
    match key.0 {
        0 => Priority::First,
        1 => Priority::Hinted,
        2 => Priority::Seen,
        3 => Priority::Graph {
            distance: key.1,
            references: key.2 .0,
        },
        _ => Priority::Refresh,
    }
}

impl ResolutionQueue {
    /// Ask for `did` to be read. Returns at once.
    pub fn add(&self, did: &str, priority: Priority) {
        let added = self.state.lock().expect("queue").add(did, priority);
        if added {
            let _ = self.arrived.0.try_send(());
        }
    }

    fn take(&self) -> Option<String> {
        self.state.lock().expect("queue").take(Instant::now())
    }

    fn done(&self, did: &str, read: &ServerRead, reading: usize) {
        let mut state = self.state.lock().expect("queue");
        let now = Instant::now();
        let unchanged = read.outcome == Outcome::Read
            && read.freshness == crate::discover::Freshness::Unchanged;
        state.done(did, read.outcome, unchanged, read.channels.len(), now);
        if let Some(line) = state.report(now, reading) {
            log::info!("{line}");
        }
    }

    fn next_due(&self) -> Option<Instant> {
        self.state.lock().expect("queue").next_due()
    }

    /// `dids` in the order a refresh should read them: never read by this process first, in
    /// the order given, then longest since they were read.
    pub(crate) fn oldest_read_first(&self, mut dids: Vec<String>) -> Vec<String> {
        let state = self.state.lock().expect("queue");
        dids.sort_by_key(|did| state.read_at.get(did).copied());
        dids
    }

    async fn arrival(&self) {
        if self.arrived.1.recv().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Who is ready, best first, without taking anybody.
    #[cfg(test)]
    pub(crate) fn ready(&self) -> Vec<String> {
        self.state
            .lock()
            .expect("queue")
            .ready
            .values()
            .cloned()
            .collect()
    }

    /// Whether `did` is ready, being read, or waiting out a retry.
    #[cfg(test)]
    pub(crate) fn holds(&self, did: &str) -> bool {
        self.state.lock().expect("queue").dids.contains_key(did)
    }
}

/// What reading one person's server came to.
pub(crate) struct ServerRead {
    pub outcome: Outcome,
    pub freshness: crate::discover::Freshness,
    /// What reading down each of their channels came to; empty unless they were read.
    pub channels: Vec<crate::sightings::ChannelRead>,
}

impl ServerRead {
    /// This identity, which local state holds and nothing reads over the network.
    fn local() -> Self {
        ServerRead {
            outcome: Outcome::Read,
            freshness: crate::discover::Freshness::Unchanged,
            channels: Vec::new(),
        }
    }
}

/// Read one person's server: their directory, then every channel it names that is
/// readable from here. The one read the reader and the tests both make.
pub(crate) async fn read_server<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    did: &str,
    now_iso: &str,
) -> ServerRead {
    let (visit, freshness) = read_person_reporting(ctx, did, now_iso).await;
    let (outcome, channels) = match visit {
        Visit::Read { record, .. } => (
            Outcome::Read,
            read_channels(ctx, own_did, did, &record.channels, now_iso).await,
        ),
        Visit::Absent => (Outcome::Absent, Vec::new()),
        Visit::Unreachable { .. } => (Outcome::Unknown, Vec::new()),
    };
    ServerRead {
        outcome,
        freshness,
        channels,
    }
}

/// Until something is asked for or a retry comes due.
async fn until_more(queue: &ResolutionQueue) {
    match queue.next_due() {
        Some(at) => {
            let wait = at.saturating_duration_since(Instant::now());
            n0_future::future::race(queue.arrival(), n0_future::time::sleep(wait)).await;
        }
        None => queue.arrival().await,
    }
}

/// Read whoever is asked for, forever, as many at once as the DHT allowance leaves room for.
///
/// Raced beside the discovery loop in its task rather than spawned, as a drain pump is: it
/// shares that loop's context, ends with it, and needs no `Send`, which a browser's futures
/// are not.
pub(crate) async fn run_queue<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    now_iso: &impl Fn() -> String,
) {
    let queue = ctx.asks.queue();
    let limit = pin_pkarr::in_flight()
        .saturating_sub(KEPT_FOR_SCREENS)
        .max(1);
    let mut reading = n0_future::FuturesUnordered::new();
    loop {
        while reading.len() < limit {
            let Some(did) = queue.take() else { break };
            if did == own_did {
                // Local state holds this identity; reading it over the network would be told,
                // staler, what is already here.
                queue.done(&did, &ServerRead::local(), reading.len());
                continue;
            }
            let now = now_iso();
            reading.push(async move {
                let read = read_server(ctx, own_did, &did, &now).await;
                (did, read)
            });
        }
        if reading.is_empty() {
            until_more(&queue).await;
            continue;
        }
        let finished = n0_future::future::race(async { reading.next().await }, async {
            until_more(&queue).await;
            None
        })
        .await;
        if let Some((did, read)) = finished {
            queue.done(&did, &read, reading.len());
        }
    }
}

/// What draining the queue read, by how it came back.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct Drained {
    /// Read for the first time.
    pub new: Vec<String>,
    /// Held, and their pointer had moved.
    pub moved: usize,
    /// Held, and their pointer had not moved.
    pub unchanged: usize,
    /// Nobody answered, or somebody answered and they publish nothing.
    pub unreachable: usize,
    /// What reading down each person's channels came to, in order.
    pub channels: Vec<crate::sightings::ChannelRead>,
}

/// Read everybody ready now, one at a time, including whoever those reads queue — what the
/// reader does, in an order a test can follow. Retries are left waiting.
#[cfg(test)]
pub(crate) async fn drain_ready<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    now_iso: &str,
) -> Drained {
    use crate::discover::Freshness;
    let queue = ctx.asks.queue();
    let mut drained = Drained::default();
    while let Some(did) = queue.take() {
        if did == own_did {
            queue.done(&did, &ServerRead::local(), 0);
            continue;
        }
        let read = read_server(ctx, own_did, &did, now_iso).await;
        match (read.outcome, read.freshness) {
            (Outcome::Read, Freshness::New) => drained.new.push(did.clone()),
            (Outcome::Read, Freshness::Moved) => drained.moved += 1,
            (Outcome::Read, Freshness::Unchanged) => drained.unchanged += 1,
            _ => drained.unreachable += 1,
        }
        queue.done(&did, &read, 0);
        drained.channels.extend(read.channels);
    }
    drained
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(distance: u32, references: usize) -> Priority {
        Priority::Graph {
            distance,
            references,
        }
    }

    fn drain(state: &mut State, now: Instant) -> Vec<String> {
        std::iter::from_fn(|| state.take(now)).collect()
    }

    #[test]
    fn reads_in_tier_order_then_nearest_then_most_named_then_first_asked() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("refresh", Priority::Refresh);
        state.add("far", graph(3, 9));
        state.add("near-few", graph(1, 1));
        state.add("near-many", graph(1, 5));
        state.add("seen-a", Priority::Seen);
        state.add("seen-b", Priority::Seen);
        state.add("hinted", Priority::Hinted);
        state.add("member", Priority::First);
        assert_eq!(
            drain(&mut state, now),
            [
                "member",
                "hinted",
                "seen-a",
                "seen-b",
                "near-many",
                "near-few",
                "far",
                "refresh"
            ]
        );
    }

    #[test]
    fn a_second_ask_moves_somebody_up_and_never_down() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", graph(2, 0));
        state.add("b", Priority::Seen);
        state.add("a", Priority::First);
        state.add("b", Priority::Refresh);
        assert_eq!(drain(&mut state, now), ["a", "b"]);
    }

    #[test]
    fn somebody_being_read_is_not_asked_for_again() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Seen);
        assert_eq!(state.take(now).as_deref(), Some("a"));
        assert!(!state.add("a", Priority::First));
        assert_eq!(state.take(now), None);
        state.done("a", Outcome::Read, false, 0, now);
        assert!(state.add("a", Priority::Seen), "asked again once read");
    }

    #[test]
    fn a_found_read_leaves_nothing_behind() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Seen);
        state.take(now);
        state.done("a", Outcome::Read, false, 0, now);
        assert!(state.dids.is_empty());
        assert!(state.later.is_empty());
        assert_eq!(state.next_due(), None);
    }

    #[test]
    fn unknown_retries_soon_and_backs_off_to_a_ceiling() {
        let mut state = State::default();
        let mut now = Instant::now();
        state.add("a", Priority::Seen);
        let mut waits = Vec::new();
        for _ in 0..8 {
            assert_eq!(state.take(now).as_deref(), Some("a"));
            state.done("a", Outcome::Unknown, false, 0, now);
            let due = state.next_due().expect("retried");
            waits.push(due.duration_since(now));
            assert_eq!(
                state.take(due - Duration::from_millis(1)),
                None,
                "not before"
            );
            now = due;
        }
        let mins: Vec<u64> = waits.iter().map(|w| w.as_secs() / 60).collect();
        assert_eq!(mins, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn a_refresh_goes_to_whoever_has_waited_longest() {
        let queue = ResolutionQueue::default();
        let now = Instant::now();
        {
            let mut state = queue.state.lock().unwrap();
            for (did, after) in [("b", 1), ("a", 2)] {
                state.add(did, Priority::Seen);
                state.take(now);
                state.done(
                    did,
                    Outcome::Read,
                    false,
                    0,
                    now + Duration::from_secs(after),
                );
            }
        }
        assert_eq!(
            queue.oldest_read_first(vec!["a".into(), "c".into(), "b".into()]),
            ["c", "b", "a"],
        );
    }

    #[test]
    fn a_lone_read_is_reported_once_the_queue_goes_idle() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Seen);
        state.add("b", Priority::Seen);
        state.take(now);
        state.done("a", Outcome::Read, false, 0, now);
        assert_eq!(state.report(now, 0), None, "b is still ready");
        state.take(now);
        state.done("b", Outcome::Read, true, 2, now);
        let line = state.report(now, 0).expect("idle now");
        assert!(line.contains("read 2 (1 unchanged, channels 2)"), "{line}");
        assert_eq!(state.report(now, 0), None, "and the window starts afresh");
    }

    #[test]
    fn absent_waits_hours() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Seen);
        state.take(now);
        state.done("a", Outcome::Absent, false, 0, now);
        assert_eq!(state.next_due(), Some(now + ABSENT_AGAIN));
        assert_eq!(
            state.take(now + ABSENT_AGAIN - Duration::from_secs(1)),
            None
        );
        assert_eq!(state.take(now + ABSENT_AGAIN).as_deref(), Some("a"));
    }

    #[test]
    fn a_retry_keeps_waiting_when_asked_again_and_returns_with_the_sooner_reason() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Refresh);
        state.take(now);
        state.done("a", Outcome::Unknown, false, 0, now);
        assert!(!state.add("a", Priority::First));
        assert_eq!(state.take(now), None, "still waiting out the retry");
        state.add("b", Priority::Seen);
        let due = state.next_due().expect("due");
        assert_eq!(drain(&mut state, due), ["a", "b"], "back as First");
    }

    #[test]
    fn a_retry_due_returns_behind_what_its_tier_already_holds() {
        let mut state = State::default();
        let now = Instant::now();
        state.add("a", Priority::Seen);
        state.take(now);
        state.done("a", Outcome::Unknown, false, 0, now);
        state.add("b", Priority::Seen);
        let due = state.next_due().expect("due");
        assert_eq!(drain(&mut state, due), ["b", "a"]);
    }
}
