//! People to read now: a did goes in, and a reader beside the discovery loop reads their
//! directory and records it — without the producer waiting, and without a pass.
//!
//! Something here knows it wants somebody read the moment it happens (a member seated in an
//! own channel is a stranger to `get` until their reach is held), and before this it could
//! only wait out discovery's cadence. Memory only: everything that must survive a restart is
//! derived from the doc by the next discovery pass anyway (a standing member with no record
//! is at the front of it), so a queue lost with its process costs a cadence and nothing else.
//!
//! Only this identity's own commands and passes put anybody here. A knock never does, so a
//! stranger cannot spend our reads.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use n0_future::StreamExt;

use crate::discover::{read_new, Candidate, DiscoverContext};

/// How many people are read at once. A read is a DHT lookup and a download, both mostly
/// waiting, so a few overlap cheaply; more would be a burst nobody asked for.
const MAX_READING: usize = 4;

/// The queue. Cloned into whatever may ask; every clone is the same queue.
#[derive(Clone)]
pub struct PersonReads {
    state: Arc<Mutex<State>>,
    arrived: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

#[derive(Default)]
struct State {
    /// Waiting to be read, oldest first.
    waiting: VecDeque<String>,
    /// Waiting or being read. A did here is not added again: a second ask for somebody
    /// already on their way is answered by the read already coming.
    known: BTreeSet<String>,
}

impl Default for PersonReads {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            arrived: async_channel::bounded(1),
        }
    }
}

impl PersonReads {
    /// Ask for `did` to be read. Returns at once.
    pub fn read(&self, did: &str) {
        let mut state = self.state.lock().expect("person reads");
        if state.known.insert(did.to_string()) {
            state.waiting.push_back(did.to_string());
            let _ = self.arrived.0.try_send(());
        }
    }

    fn next(&self) -> Option<String> {
        self.state.lock().expect("person reads").waiting.pop_front()
    }

    fn done(&self, did: &str) {
        self.state.lock().expect("person reads").known.remove(did);
    }

    async fn arrival(&self) {
        if self.arrived.1.recv().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Whether `did` is waiting or being read.
    #[cfg(test)]
    pub(crate) fn holds(&self, did: &str) -> bool {
        self.state.lock().expect("person reads").known.contains(did)
    }
}

/// Read whoever is asked for, forever, a few at a time.
///
/// Raced beside the discovery loop in its task rather than spawned, as a drain pump is: it
/// shares that loop's context, ends with it, and needs no `Send`, which a browser's futures
/// are not.
pub(crate) async fn run_person_reads<N: crate::net::Network>(
    ctx: &DiscoverContext<N>,
    own_did: &str,
    now_iso: &impl Fn() -> String,
) {
    let queue = ctx.asks.people();
    let mut reading = n0_future::FuturesUnordered::new();
    loop {
        while reading.len() < MAX_READING {
            let Some(did) = queue.next() else { break };
            if did == own_did {
                // Local state holds this identity; reading it over the network would be told,
                // staler, what is already here.
                queue.done(&did);
                continue;
            }
            let now = now_iso();
            reading.push(async move {
                let candidate = Candidate {
                    did: did.clone(),
                    distance: 0,
                    references: 0,
                    requested: false,
                };
                let read = read_new(ctx, &candidate, &now).await.is_some();
                (did, read)
            });
        }
        if reading.is_empty() {
            queue.arrival().await;
            continue;
        }
        let finished = n0_future::future::race(async { reading.next().await }, async {
            queue.arrival().await;
            None
        })
        .await;
        if let Some((did, read)) = finished {
            queue.done(&did);
            let short = did.get(did.len().saturating_sub(8)..).unwrap_or(&did);
            if read {
                log::info!("curator people: read …{short}");
            } else {
                log::info!("curator people: could not read …{short}; discovery will try again");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_ask_for_somebody_on_their_way_adds_nothing() {
        let reads = PersonReads::default();
        reads.read("did:dht:a");
        reads.read("did:dht:a");
        reads.read("did:dht:b");
        assert_eq!(reads.next().as_deref(), Some("did:dht:a"));
        reads.read("did:dht:a");
        assert_eq!(
            reads.next().as_deref(),
            Some("did:dht:b"),
            "a is being read"
        );
        assert_eq!(reads.next(), None);
        reads.done("did:dht:a");
        reads.read("did:dht:a");
        assert_eq!(
            reads.next().as_deref(),
            Some("did:dht:a"),
            "read again once done"
        );
    }
}
