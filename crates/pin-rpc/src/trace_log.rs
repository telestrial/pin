//! iroh reports through `tracing`; Pin's logs are `log`. This carries one into the other.
//!
//! With no `tracing` subscriber installed, `tracing`'s `log` feature does the carrying on
//! its own, and gets spans wrong: a span macro that no subscriber enabled still writes a
//! `log` record of the span's name and fields, at the SPAN'S level. iroh names its
//! per-connection spans with `error_span!`, so every sync a peer opened with us was
//! written to the log as `[iroh_docs::net][ERROR] accept; peer=…` — ~770 of them in one
//! desktop log, each an ordinary connection, none an error. And the events inside those
//! spans lost them: a genuine `sync failed` arrived with no peer and no document.
//!
//! So spans are never written here. They are held while open, and each event is written
//! with the spans it ran inside, as `accept{peer=…}: sync failed …`.
//!
//! A `log` logger must be installed before `install`: what is written is decided once per
//! call site, by asking that logger, when the call site is first seen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

/// Route `tracing` into `log` for the rest of the process. False when a subscriber was
/// already installed, which leaves that one in place.
pub fn install() -> bool {
    tracing::subscriber::set_global_default(ToLog::default()).is_ok()
}

#[derive(Default)]
struct ToLog {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Open>>,
}

/// A span still open: what an event inside it is prefixed with.
struct Open {
    name: &'static str,
    fields: String,
    refs: usize,
}

thread_local! {
    /// The spans entered on this thread, innermost last.
    static ENTERED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The least severe span held: see `enabled`.
const SPANS_FROM: Level = Level::INFO;

fn level(l: &Level) -> log::Level {
    match *l {
        Level::ERROR => log::Level::Error,
        Level::WARN => log::Level::Warn,
        Level::INFO => log::Level::Info,
        Level::DEBUG => log::Level::Debug,
        Level::TRACE => log::Level::Trace,
    }
}

/// An event's or span's fields as ` name=value` pairs, with an event's message apart.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.rest, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }
}

impl ToLog {
    /// `name{fields}:` for each span `ids` names that is still open, outermost first.
    fn context(&self, ids: &[u64]) -> String {
        let open = self.open.lock().expect("open spans");
        let mut out = String::new();
        for id in ids {
            if let Some(s) = open.get(id) {
                let _ = write!(out, "{}{{{}}}: ", s.name, s.fields.trim_start());
            }
        }
        out
    }
}

impl Subscriber for ToLog {
    fn register_callsite(&self, meta: &'static Metadata<'static>) -> Interest {
        if self.enabled(meta) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        // A span is never written, only carried by the events inside it, so the log's level
        // filter is no reason to drop it: iroh opens `connect{peer, namespace}` at INFO
        // around a WARN `sync failed`, and a dependency admitted at WARN would otherwise
        // print that warning without saying which document or peer it was about. Held from
        // INFO up; DEBUG and TRACE spans are opened too often to be worth the bookkeeping.
        if meta.is_span() {
            return *meta.level() <= SPANS_FROM;
        }
        log::logger().enabled(
            &log::Metadata::builder()
                .level(level(meta.level()))
                .target(meta.target())
                .build(),
        )
    }

    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        use tracing::level_filters::LevelFilter;
        let events = match log::max_level() {
            log::LevelFilter::Off => LevelFilter::OFF,
            log::LevelFilter::Error => LevelFilter::ERROR,
            log::LevelFilter::Warn => LevelFilter::WARN,
            log::LevelFilter::Info => LevelFilter::INFO,
            log::LevelFilter::Debug => LevelFilter::DEBUG,
            log::LevelFilter::Trace => LevelFilter::TRACE,
        };
        Some(events.max(LevelFilter::from_level(SPANS_FROM)))
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        self.open.lock().expect("open spans").insert(
            id,
            Open {
                name: attrs.metadata().name(),
                fields: fields.rest,
                refs: 1,
            },
        );
        Id::from_u64(id)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut fields = Fields::default();
        values.record(&mut fields);
        if let Some(s) = self
            .open
            .lock()
            .expect("open spans")
            .get_mut(&span.into_u64())
        {
            s.fields.push_str(&fields.rest);
        }
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let meta = event.metadata();
        let mut fields = Fields::default();
        event.record(&mut fields);
        let context = match event.parent() {
            Some(parent) => self.context(&[parent.into_u64()]),
            None if event.is_root() => String::new(),
            None => ENTERED.with(|e| self.context(&e.borrow())),
        };
        log::logger().log(
            &log::Record::builder()
                .level(level(meta.level()))
                .target(meta.target())
                .module_path(meta.module_path())
                .file(meta.file())
                .line(meta.line())
                .args(format_args!("{context}{}{}", fields.message, fields.rest))
                .build(),
        );
    }

    fn enter(&self, span: &Id) {
        ENTERED.with(|e| e.borrow_mut().push(span.into_u64()));
    }

    fn exit(&self, span: &Id) {
        let id = span.into_u64();
        ENTERED.with(|e| {
            let mut e = e.borrow_mut();
            if let Some(at) = e.iter().rposition(|x| *x == id) {
                e.remove(at);
            }
        });
    }

    fn clone_span(&self, span: &Id) -> Id {
        if let Some(s) = self
            .open
            .lock()
            .expect("open spans")
            .get_mut(&span.into_u64())
        {
            s.refs += 1;
        }
        span.clone()
    }

    fn try_close(&self, span: Id) -> bool {
        let mut open = self.open.lock().expect("open spans");
        let id = span.into_u64();
        let Some(s) = open.get_mut(&id) else {
            return false;
        };
        s.refs -= 1;
        if s.refs == 0 {
            open.remove(&id);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A logger that keeps what it is given, admitting WARN and above as the desktop log
    /// admits a dependency.
    struct Kept(Mutex<Vec<(log::Level, String, String)>>);

    static KEPT: Kept = Kept(Mutex::new(Vec::new()));

    impl log::Log for Kept {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Warn
        }
        fn log(&self, r: &log::Record) {
            self.0
                .lock()
                .unwrap()
                .push((r.level(), r.target().to_string(), r.args().to_string()));
        }
        fn flush(&self) {}
    }

    /// `log` takes one logger per process, so both properties are checked through one
    /// install rather than two tests racing for it.
    #[test]
    fn spans_are_not_written_and_events_carry_them() {
        log::set_logger(&KEPT).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
        let sub = ToLog::default();
        tracing::subscriber::with_default(sub, || {
            let span =
                tracing::error_span!("accept", peer = %"7cec6d", namespace = tracing::field::Empty);
            let _in = span.enter();
            span.record("namespace", "0717");
            tracing::warn!(origin = "Accept", "sync failed");
            tracing::info!("not admitted");
            drop(_in);

            // An INFO span, below what the logger admits, still names its WARN events.
            let connect = tracing::info_span!("connect", peer = %"4f13aa", namespace = %"70d080");
            let _in = connect.enter();
            tracing::warn!(origin = "Connect(DirectJoin)", "sync failed");
            drop(_in);

            // A DEBUG span is not held.
            let fine = tracing::debug_span!("fine", n = 1);
            let _in = fine.enter();
            tracing::warn!("outside any held span");
        });
        let kept = KEPT.0.lock().unwrap();
        assert_eq!(
            *kept,
            vec![
                (
                    log::Level::Warn,
                    module_path!().to_string(),
                    "accept{peer=7cec6d namespace=0717}: sync failed origin=Accept".to_string()
                ),
                (
                    log::Level::Warn,
                    module_path!().to_string(),
                    "connect{peer=4f13aa namespace=70d080}: sync failed origin=Connect(DirectJoin)"
                        .to_string()
                ),
                (
                    log::Level::Warn,
                    module_path!().to_string(),
                    "outside any held span".to_string()
                ),
            ],
            "no span is a line, an INFO span names its events, a DEBUG span is not held"
        );
    }
}
