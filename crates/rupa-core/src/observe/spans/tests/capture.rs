//! A small `tracing` subscriber that keeps what it is told.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Dispatch, Event, Level, Metadata, Subscriber, dispatcher};

/// A span or event as the subscriber saw it.
#[derive(Debug)]
pub(super) struct Seen {
    pub(super) name: &'static str,
    pub(super) target: String,
    pub(super) level: Level,
    pub(super) fields: BTreeMap<&'static str, String>,
    /// The index of the span it was made in.
    pub(super) parent: Option<usize>,
}

impl Seen {
    fn new(metadata: &Metadata<'_>, parent: Option<usize>) -> Self {
        Self {
            name: metadata.name(),
            target: metadata.target().to_owned(),
            level: *metadata.level(),
            fields: BTreeMap::new(),
            parent,
        }
    }

    pub(super) fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
}

impl Visit for Seen {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields.insert(field.name(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.fields.insert(field.name(), format!("{value:?}"));
    }
}

/// Everything the subscriber was told.
#[derive(Debug, Default)]
pub(super) struct Log {
    pub(super) spans: Vec<Seen>,
    pub(super) events: Vec<Seen>,
    pub(super) entered: Vec<usize>,
}

/// Takes everything up to `max`.
#[derive(Clone)]
pub(super) struct Capture {
    max: Level,
    log: Arc<Mutex<Log>>,
}

impl Capture {
    pub(super) fn new(max: Level) -> Self {
        Self {
            max,
            log: Arc::default(),
        }
    }

    pub(super) fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().expect("no test panics while it records")
    }

    /// This as a dispatcher, to make the default of a thread or a future.
    pub(super) fn dispatch(&self) -> Dispatch {
        /// While a second dispatcher lives, `tracing` asks all of them about a
        /// callsite, not only the one of the thread that reaches it first.
        static OTHER: LazyLock<Dispatch> =
            LazyLock::new(|| Dispatch::new(Capture::new(Level::TRACE)));

        LazyLock::force(&OTHER);

        Dispatch::new(self.clone())
    }

    /// Runs `run` with this as the thread's subscriber.
    pub(super) fn during<T>(&self, run: impl FnOnce() -> T) -> T {
        dispatcher::with_default(&self.dispatch(), run)
    }
}

/// The index of the span `id` names.
fn index(id: &Id) -> usize {
    usize::try_from(id.into_u64() - 1).expect("a test makes few spans")
}

impl Subscriber for Capture {
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::sometimes()
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.max
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let mut log = self.log();
        let mut span = Seen::new(attributes.metadata(), log.entered.last().copied());

        attributes.record(&mut span);
        log.spans.push(span);

        Id::from_u64(log.spans.len() as u64)
    }

    fn record(&self, id: &Id, values: &Record<'_>) {
        values.record(&mut self.log().spans[index(id)]);
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut log = self.log();
        let mut seen = Seen::new(event.metadata(), log.entered.last().copied());

        event.record(&mut seen);
        log.events.push(seen);
    }

    fn enter(&self, id: &Id) {
        self.log().entered.push(index(id));
    }

    fn exit(&self, _: &Id) {
        self.log().entered.pop();
    }
}
