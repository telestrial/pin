//! Doc event streams read without pause, so the doc never waits on a loop.
//!
//! iroh-docs hands every write's event to each subscriber and waits for each to take it,
//! and the store's one worker serves every doc this identity holds. A subscription that is
//! alive but unread therefore stops every read and write once its buffers fill — about 320
//! events (see `testnet::probe`). A loop that reads its stream only while idle leaves it
//! unread for as long as its pass runs, which is seconds when the pass publishes or crawls,
//! and a sync burst at boot fills it in that time.
//!
//! So a stream is handed to a [`Drain`], whose pump reads every stream it holds as fast as
//! events come and queues them, unbounded, for the loop to take when it is ready. The pump
//! is a future polled beside the loop in the same task, never spawned: it stops when the
//! loop is aborted, which a spawned reader would outlive while holding the store open, and
//! it needs no `Send`, which a browser's futures are not.

use std::future::Future;

use n0_future::{boxed::BoxStream, StreamExt as _};

/// Ten, a hundred, a thousand…: the depths a growing queue is reported at, so a backlog
/// shows in the log without a line per event.
trait PowerOfTen {
    fn is_power_of_ten(self) -> bool;
}

impl PowerOfTen for usize {
    fn is_power_of_ten(mut self) -> bool {
        if self == 0 {
            return false;
        }
        while self % 10 == 0 {
            self /= 10;
        }
        self == 1
    }
}

/// Where streams are handed to be drained. Cheap to clone; streams can be added at any time,
/// including while the pump is running.
pub(crate) struct Drain<T> {
    add: async_channel::Sender<BoxStream<T>>,
}

impl<T> Clone for Drain<T> {
    fn clone(&self) -> Self {
        Self {
            add: self.add.clone(),
        }
    }
}

impl<T> Drain<T> {
    /// Hand over a stream to be read from now on.
    pub(crate) fn add(&self, stream: BoxStream<T>) {
        // Unbounded, so this never waits; it fails only once the pump has gone, and then
        // there is nobody to read the stream for anyway.
        let _ = self.add.try_send(stream);
    }
}

/// A drain, the pump that must be polled for it to read anything, and the queue its events
/// land in. Poll the pump beside whatever reads the queue — `n0_future::future::race` with
/// the loop — for as long as the streams should be read. It never finishes.
///
/// `label` names the loop in what the drain logs: a stream that ends, which leaves that loop
/// waking on its cadence alone, and a queue growing past each power of ten from 10,000,
/// which says the loop is not keeping up.
pub(crate) fn drain<T: 'static>(
    label: &'static str,
) -> (
    Drain<T>,
    impl Future<Output = ()>,
    async_channel::Receiver<T>,
) {
    let (add, adds) = async_channel::unbounded::<BoxStream<T>>();
    let (tell, told) = async_channel::unbounded::<T>();
    let pump = async move {
        let mut streams: n0_future::MergeUnbounded<BoxStream<T>> = n0_future::MergeUnbounded::new();
        // Whether `streams` holds any that have not ended. A merge with none answers `None`
        // at once, so racing it while empty would spin.
        let mut live = false;
        loop {
            if !live {
                match adds.recv().await {
                    Ok(stream) => {
                        streams.push(stream);
                        live = true;
                    }
                    // Nothing can be added any more, and nothing is left to read.
                    Err(_) => std::future::pending::<()>().await,
                }
                continue;
            }
            enum Step<S, T> {
                Added(Option<S>),
                Read(Option<T>),
            }
            let step =
                n0_future::future::race(async { Step::Added(adds.recv().await.ok()) }, async {
                    Step::Read(streams.next().await)
                })
                .await;
            match step {
                Step::Added(Some(stream)) => streams.push(stream),
                // No more will be added; read what is held to its end.
                Step::Added(None) => {
                    while let Some(event) = streams.next().await {
                        let _ = tell.try_send(event);
                    }
                    std::future::pending::<()>().await
                }
                // Unbounded, so this never waits; a queue nobody reads any more is dropped.
                Step::Read(Some(event)) => {
                    let _ = tell.try_send(event);
                    let queued = tell.len();
                    if queued >= 10_000 && queued.is_power_of_ten() {
                        log::warn!(
                            "{label}: {queued} doc events queued unread; the loop is not keeping up"
                        );
                    }
                }
                Step::Read(None) => {
                    log::warn!(
                        "{label}: every doc event stream it read has ended; it wakes on its cadence alone until another is added"
                    );
                    live = false;
                }
            }
        }
    };
    (Drain { add }, pump, told)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::testnet::{Identity, World};

    /// The wedge's own reproduction with the stream drained: the same writes that stop the
    /// doc behind an unread subscription go through, and a read after them answers, though
    /// nothing takes from the queue until the end.
    #[tokio::test]
    async fn a_drained_subscription_never_stops_the_doc() {
        let world = World::new();
        let me = Identity::new(&world, 1).await;
        let (drain, pump, queue) = super::drain("test");
        drain.add(Box::pin(me.doc.subscribe().await.expect("subscribe")));

        // A regression panics here naming the write, and the run then hangs in teardown: a
        // store whose worker has stuck does not shut down behind it.
        let writes = async {
            for i in 0..1_000 {
                let rkey = format!("r{i};");
                let write = crate::write_record(&me.doc, me.author_id, "probe", &rkey, vec![1]);
                tokio::time::timeout(Duration::from_secs(2), write)
                    .await
                    .unwrap_or_else(|_| panic!("the doc stopped answering at write {i}"))
                    .expect("write");
            }
            crate::read_record(&me.doc, &me.blobs, me.author_id, "probe", "r0;")
                .await
                .expect("read")
        };
        let read = n0_future::future::race(
            async {
                pump.await;
                None
            },
            async { Some(writes.await) },
        )
        .await
        .expect("the pump never finishes");

        assert_eq!(read.as_deref(), Some(&[1u8][..]));
        assert!(queue.len() >= 1_000, "every write's event was queued");
    }

    /// A growing queue is reported at 10,000, 100,000 and so on, and nowhere between.
    #[test]
    fn a_backlog_is_reported_at_each_power_of_ten() {
        use super::PowerOfTen as _;
        let reported: Vec<usize> = (1..=1_000_000)
            .filter(|n: &usize| *n >= 10_000 && n.is_power_of_ten())
            .collect();
        assert_eq!(reported, vec![10_000, 100_000, 1_000_000]);
    }

    /// A stream added while the pump is already running is read too — how channel sync hands
    /// over each channel it starts watching.
    #[tokio::test]
    async fn a_stream_added_later_is_read() {
        let (drain, pump, queue) = super::drain::<u8>("test");
        let later = drain.clone();
        n0_future::future::race(pump, async move {
            drain.add(Box::pin(n0_future::stream::iter([1u8, 2])));
            tokio::time::sleep(Duration::from_millis(50)).await;
            later.add(Box::pin(n0_future::stream::iter([3u8])));
            tokio::time::sleep(Duration::from_millis(50)).await;
        })
        .await;
        let mut got = Vec::new();
        while let Ok(v) = queue.try_recv() {
            got.push(v);
        }
        got.sort();
        assert_eq!(got, vec![1, 2, 3]);
    }
}
