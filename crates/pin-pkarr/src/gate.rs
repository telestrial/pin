//! How many DHT operations this process runs at once, and what they came back with.
//!
//! Every lookup and publish waits for a slot here, so how hard the process goes at the DHT
//! is ONE number rather than whatever each caller chose. Each operation touches on the
//! order of a hundred DHT nodes, and every node is an entry in the home gateway's NAT
//! table, so concurrency here is what decides whether that table fills.
//!
//! The report is how a run finds out what broke: a minute's lookups by outcome, publishes
//! by outcome, the most in flight at once, and how long anything waited for a slot. It is
//! logged when an operation finishes and a minute has passed since the last one, so an idle
//! process logs nothing.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use web_time::Instant;

use crate::Lookup;

/// Operations in flight at once, unless [`set_in_flight`] chose otherwise before the
/// first one.
///
/// PROVISIONAL, and set to go hard rather than to be safe (John, 2026-10-24: "go as hard as
/// we can and find out what breaks"). 32 is the highest measured with no present key read
/// as absent (`pin-spikes/crawl-aperture-probe`, 2026-10-21: 512 of 512 found at 32, 2.7%
/// missed at 64), on a machine whose home gateway nonetheless fills its table at that rate
/// for fresh keys. Lower it when what breaks says so.
pub const DEFAULT_IN_FLIGHT: usize = 32;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(DEFAULT_IN_FLIGHT);
static GATE: OnceLock<Gate> = OnceLock::new();

/// Choose how many operations run at once. Only the first operation reads it, so it must
/// be set before any lookup or publish; `false` when it came too late to apply.
pub fn set_in_flight(n: usize) -> bool {
    IN_FLIGHT.store(n.max(1), Ordering::Relaxed);
    GATE.get().is_none()
}

/// How many operations run at once: the size the gate was built with, or will be.
pub fn in_flight() -> usize {
    GATE.get()
        .map(|g| g.cap)
        .unwrap_or_else(|| IN_FLIGHT.load(Ordering::Relaxed))
}

/// The process's gate, built at its first use with the chosen size.
pub(crate) fn gate() -> &'static Gate {
    GATE.get_or_init(|| Gate::new(IN_FLIGHT.load(Ordering::Relaxed)))
}

/// A slot held for one operation; released when dropped.
pub(crate) struct Slot<'a> {
    gate: &'a Gate,
    _permit: async_lock::SemaphoreGuard<'a>,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.gate.running.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A cap on operations in flight, with what they came back with.
pub(crate) struct Gate {
    cap: usize,
    slots: async_lock::Semaphore,
    running: AtomicUsize,
    window: Mutex<Window>,
}

/// One reporting window's tallies.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Window {
    pub found: usize,
    pub absent: usize,
    pub unknown: usize,
    pub published: usize,
    pub publish_failed: usize,
    pub most_in_flight: usize,
    pub waited: usize,
    pub longest_wait_ms: u64,
    started: Option<Instant>,
}

/// How long a window runs before it is reported.
const REPORT_EVERY: Duration = Duration::from_secs(60);

impl Gate {
    pub(crate) fn new(cap: usize) -> Self {
        Gate {
            cap: cap.max(1),
            slots: async_lock::Semaphore::new(cap.max(1)),
            running: AtomicUsize::new(0),
            window: Mutex::new(Window::default()),
        }
    }

    /// Wait for a slot.
    pub(crate) async fn enter(&self) -> Slot<'_> {
        let asked = Instant::now();
        let permit = match self.slots.try_acquire() {
            Some(permit) => permit,
            None => {
                let permit = self.slots.acquire().await;
                let waited = asked.elapsed().as_millis() as u64;
                if let Ok(mut w) = self.window.lock() {
                    w.waited += 1;
                    w.longest_wait_ms = w.longest_wait_ms.max(waited);
                }
                permit
            }
        };
        let now = self.running.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(mut w) = self.window.lock() {
            w.most_in_flight = w.most_in_flight.max(now);
        }
        Slot {
            gate: self,
            _permit: permit,
        }
    }

    /// A slot if one is free now.
    #[cfg(test)]
    pub(crate) fn try_enter(&self) -> Option<Slot<'_>> {
        let permit = self.slots.try_acquire()?;
        self.running.fetch_add(1, Ordering::Relaxed);
        Some(Slot {
            gate: self,
            _permit: permit,
        })
    }

    /// Count a lookup's outcome, and report the window if it has run its course.
    pub(crate) fn looked_up(&self, outcome: &Result<Lookup, String>) {
        self.tally(|w| match outcome {
            Ok(Lookup::Found(_)) => w.found += 1,
            Ok(Lookup::Absent) => w.absent += 1,
            _ => w.unknown += 1,
        });
    }

    /// Count a publish's outcome, and report the window if it has run its course.
    pub(crate) fn published(&self, ok: bool) {
        self.tally(|w| {
            if ok {
                w.published += 1
            } else {
                w.publish_failed += 1
            }
        });
    }

    fn tally(&self, count: impl FnOnce(&mut Window)) {
        let Ok(mut w) = self.window.lock() else {
            return;
        };
        let started = *w.started.get_or_insert_with(Instant::now);
        count(&mut w);
        if started.elapsed() >= REPORT_EVERY {
            let done = std::mem::take(&mut *w);
            drop(w);
            log::info!(
                "pin dht: last {}s: lookups found {} absent {} unknown {}; publishes {} failed {}; at most {} of {} in flight; waited for a slot {} times, longest {} ms",
                started.elapsed().as_secs(),
                done.found,
                done.absent,
                done.unknown,
                done.published,
                done.publish_failed,
                done.most_in_flight,
                self.cap,
                done.waited,
                done.longest_wait_ms
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> Window {
        self.window.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        futures_lite::future::block_on(f)
    }

    /// AT MOST THE CAP RUNS AT ONCE, and a slot comes back when its operation ends.
    #[test]
    fn the_gate_holds_operations_to_its_cap() {
        let gate = Gate::new(3);
        let held: Vec<Slot<'_>> = (0..3).map(|_| block_on(gate.enter())).collect();
        assert!(gate.try_enter().is_none(), "a fourth waits");
        assert_eq!(gate.window().most_in_flight, 3);
        drop(held);
        assert!(gate.try_enter().is_some(), "freed when they finish");
    }

    /// Outcomes are counted by kind, so a minute of Unknowns is visible as such rather
    /// than folded into a total.
    #[test]
    fn outcomes_are_counted_by_kind() {
        let gate = Gate::new(2);
        gate.looked_up(&Ok(Lookup::Found(vec![])));
        gate.looked_up(&Ok(Lookup::Absent));
        gate.looked_up(&Ok(Lookup::Unknown("nobody".into())));
        gate.looked_up(&Err("bad key".into()));
        gate.published(true);
        gate.published(false);
        let w = gate.window();
        assert_eq!(
            (w.found, w.absent, w.unknown, w.published, w.publish_failed),
            (1, 1, 2, 1, 1)
        );
    }

    /// A slot only becomes free when the one holding it ends, and an operation that had to
    /// wait for it is counted as having waited.
    #[test]
    fn a_wait_for_a_slot_is_counted() {
        let gate = Gate::new(1);
        let first = block_on(gate.enter());
        let mut second = Box::pin(gate.enter());
        assert!(
            futures_lite::future::block_on(futures_lite::future::poll_once(&mut second)).is_none(),
            "the second waits while the first holds the only slot"
        );
        drop(first);
        let _second = block_on(second);
        assert_eq!(gate.window().waited, 1);
    }
}
