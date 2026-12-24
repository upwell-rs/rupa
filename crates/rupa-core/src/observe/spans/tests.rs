//! The `tracing` signals, seen by a small subscriber.

use std::collections::BTreeMap;
use std::fmt;
use std::future;
use std::pin::pin;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Dispatch, Event, Level, Metadata, Subscriber, dispatcher};

use crate::dialect::DialectId;
use crate::error::{ConstraintKind, ErrorKind, ResultError};
use crate::exec::ExecError;
use crate::observe::{Slow, SqlText, StatementInfo, TransactionGuard, awaited, now};
use crate::raw;

const SQL: SqlText<'_> = SqlText::Fixed("SELECT $1");

/// A unique violation whose message quotes the refused value.
#[derive(Debug, thiserror::Error)]
#[error("Key (email)=(ada@example.org) already exists")]
struct Refused;

impl From<ResultError> for Refused {
    fn from(_: ResultError) -> Self {
        Self
    }
}

impl ExecError for Refused {
    fn result_error(&self) -> Option<&ResultError> {
        None
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::Constraint(ConstraintKind::Unique)
    }
}

/// A span or event as the subscriber saw it.
#[derive(Debug)]
struct Seen {
    name: &'static str,
    target: String,
    level: Level,
    fields: BTreeMap<&'static str, String>,
    /// The index of the span it was made in.
    parent: Option<usize>,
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

    fn field(&self, name: &str) -> Option<&str> {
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
struct Log {
    spans: Vec<Seen>,
    events: Vec<Seen>,
    entered: Vec<usize>,
}

/// Takes everything up to `max`.
#[derive(Clone)]
struct Capture {
    max: Level,
    log: Arc<Mutex<Log>>,
}

impl Capture {
    fn new(max: Level) -> Self {
        Self {
            max,
            log: Arc::default(),
        }
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().expect("no test panics while it records")
    }

    /// Runs `run` with this as the thread's subscriber.
    fn during<T>(&self, run: impl FnOnce() -> T) -> T {
        /// While a second dispatcher lives, `tracing` asks all of them about a
        /// callsite, not only the one of the thread that reaches it first.
        static OTHER: LazyLock<Dispatch> =
            LazyLock::new(|| Dispatch::new(Capture::new(Level::TRACE)));

        LazyLock::force(&OTHER);

        dispatcher::with_default(&Dispatch::new(self.clone()), run)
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

fn info(sql: SqlText<'_>) -> StatementInfo<'_> {
    let query = raw().sql("SELECT 1").rows::<i64>();

    StatementInfo::new(DialectId::Postgres, query.statement(), sql)
}

fn poll<F: Future>(future: std::pin::Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn a_statement_has_a_span_and_an_event_inside_it() {
    let capture = Capture::new(Level::DEBUG);

    capture
        .during(|| now(info(SQL), Slow::default(), || Ok::<_, Refused>(())))
        .expect("the statement succeeds");

    let log = capture.log();
    let (span, event) = (&log.spans[0], &log.events[0]);

    assert_eq!((log.spans.len(), log.events.len()), (1, 1));
    assert_eq!(
        (span.name, span.target.as_str(), span.level, span.parent),
        ("statement", "rupa::statement", Level::DEBUG, None)
    );
    assert_eq!(
        (event.target.as_str(), event.level, event.parent),
        ("rupa::statement", Level::DEBUG, Some(0))
    );

    for seen in [span, event] {
        assert_eq!(seen.field("db.system.name"), Some("postgresql"));
        assert_eq!(seen.field("db.operation.name"), Some("raw"));
        assert_eq!(seen.field("db.query.text"), Some("SELECT $1"));
        assert_eq!(seen.field("outcome"), Some("succeeded"));
        assert_eq!(seen.field("error.type"), None);
    }

    assert!(event.field("elapsed_seconds").is_some());
    assert_eq!(event.field("slow"), Some("false"));
}

#[test]
fn a_failure_is_a_warning_with_its_kind() {
    let capture = Capture::new(Level::DEBUG);

    let failed = capture.during(|| now(info(SQL), Slow::default(), || Err::<(), _>(Refused)));

    let log = capture.log();

    assert!(failed.is_err());
    assert_eq!(log.events[0].level, Level::WARN);

    for seen in [&log.spans[0], &log.events[0]] {
        assert_eq!(seen.field("outcome"), Some("failed"));
        assert_eq!(seen.field("error.type"), Some("Constraint(Unique)"));
    }
}

#[test]
fn a_slow_statement_keeps_its_fields_when_only_warnings_are_taken() {
    let capture = Capture::new(Level::WARN);

    capture
        .during(|| {
            now(info(SQL), Some(Duration::ZERO).into(), || {
                Ok::<_, Refused>(())
            })
        })
        .expect("the statement succeeds");

    let log = capture.log();
    let event = &log.events[0];

    assert!(log.spans.is_empty());
    assert_eq!(
        (event.level, event.field("slow")),
        (Level::WARN, Some("true"))
    );
    assert_eq!(event.field("db.system.name"), Some("postgresql"));
    assert_eq!(event.field("db.operation.name"), Some("raw"));
    assert_eq!(event.field("db.query.text"), Some("SELECT $1"));
}

#[test]
fn statements_and_savepoints_are_children_of_their_transaction() {
    let capture = Capture::new(Level::DEBUG);

    capture.during(|| {
        let mut transaction = TransactionGuard::open(DialectId::Sqlite, 0);

        transaction.within(|| {
            now(info(SQL), Slow::default(), || Ok::<_, Refused>(())).expect("it succeeds");

            TransactionGuard::open(DialectId::Sqlite, 1).rolled_back();
        });

        transaction.committed();
        drop(TransactionGuard::open(DialectId::Sqlite, 0));
    });

    let log = capture.log();
    let spans: Vec<_> = log
        .spans
        .iter()
        .map(|span| (span.name, span.parent, span.field("outcome")))
        .collect();
    let events: Vec<_> = log
        .events
        .iter()
        .map(|event| (event.target.as_str(), event.parent, event.field("outcome")))
        .collect();

    assert_eq!(
        spans,
        [
            ("transaction", None, Some("committed")),
            ("statement", Some(0), Some("succeeded")),
            ("transaction", Some(0), Some("rolled_back")),
            ("transaction", None, Some("dropped")),
        ]
    );
    assert_eq!(
        events,
        [
            ("rupa::statement", Some(1), Some("succeeded")),
            ("rupa::transaction", Some(2), Some("rolled_back")),
            ("rupa::transaction", Some(0), Some("committed")),
            ("rupa::transaction", Some(3), Some("dropped")),
        ]
    );
    assert_eq!(log.spans[2].field("depth"), Some("1"));
    assert_eq!(log.events[1].level, Level::DEBUG);
    assert_eq!(log.events[1].field("db.system.name"), Some("sqlite"));
    assert!(log.events[1].field("elapsed_seconds").is_some());
    assert!(log.entered.is_empty());
}

#[test]
fn a_cancelled_statement_is_reported_inside_its_transaction() {
    let capture = Capture::new(Level::DEBUG);

    capture.during(|| {
        let transaction = TransactionGuard::open(DialectId::Postgres, 0);
        let mut call = pin!(transaction.awaited(awaited(
            info(SQL),
            Slow::default(),
            future::pending::<Result<(), Refused>>(),
        )));

        assert!(poll(call.as_mut()).is_pending());
        assert!(capture.log().entered.is_empty());
    });

    let log = capture.log();

    assert_eq!(log.spans[1].parent, Some(0));
    assert_eq!(log.spans[1].field("outcome"), Some("cancelled"));
    assert_eq!(
        (log.events[0].level, log.events[0].parent),
        (Level::DEBUG, Some(1))
    );
    assert_eq!(log.events[0].field("outcome"), Some("cancelled"));
    assert_eq!(log.spans[0].field("outcome"), Some("dropped"));
}

#[test]
fn values_run_time_sql_and_error_messages_never_appear() {
    let capture = Capture::new(Level::TRACE);
    let query = raw()
        .sql("SELECT made_at_run_time")
        .bind(String::from("bound-secret"))
        .rows::<i64>();
    let info = StatementInfo::new(DialectId::Postgres, query.statement(), SqlText::Runtime);

    let failed = capture.during(|| now(info, Slow::default(), || Err::<(), _>(Refused)));

    let log = capture.log();
    let everything = format!("{log:?}");

    assert!(failed.is_err());
    assert_eq!((log.spans.len(), log.events.len()), (1, 1));
    assert_eq!(log.spans[0].field("db.query.text"), None);
    assert_eq!(log.events[0].field("db.query.text"), None);

    for secret in ["bound-secret", "made_at_run_time", "ada@example.org"] {
        assert!(!everything.contains(secret), "{secret} appears");
    }
}
