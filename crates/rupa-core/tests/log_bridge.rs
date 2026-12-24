//! Each event is written once and reads the same, whichever crate writes it:
//! with `log` alone as rupa's own record; with `tracing` too as the record
//! `tracing` makes of its event until a subscriber is set, and to the
//! subscriber only from then on. `metrics` counts it beside any of them.
//!
//! The logger, and whether a subscriber was ever set, belong to the process,
//! so this file holds a single test.

#![cfg(all(feature = "log", feature = "sync"))]

#[path = "../src/observe/records/tests/capture.rs"]
mod logger;
#[cfg(feature = "metrics")]
#[path = "../src/observe/meters/tests/capture.rs"]
mod recorder;
#[cfg(feature = "tracing")]
#[path = "../src/observe/spans/tests/capture.rs"]
mod subscriber;

use std::sync::Arc;
use std::time::Duration;

use log::Level;
use rupa_core::dialect::DialectId;
use rupa_core::error::{ErrorKind, TimeoutKind};
use rupa_core::exec::ExecError;
use rupa_core::ir::TableRef;
use rupa_core::observe::{
    Failure, Fetches, MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun,
    MigrationVersion, SchemaChange, SqlText, StatementInfo, TransactionGuard, TransactionStep,
    Work, now,
};
use rupa_core::raw;
use rupa_core::schema::SchemaOp;

use logger::logged_during;

const DIALECT: DialectId = DialectId::Postgres;

/// The records of [`work`], with `<time>` for each duration.
const RECORDS: [(Level, &str, &str); 10] = [
    (
        Level::Warn,
        "rupa::connection",
        r#"connecting to postgresql failed after <time> (Other) db.system.name="postgresql" outcome="failed" error.type=Other elapsed_seconds=<time>"#,
    ),
    (
        Level::Warn,
        "rupa::pool",
        r#"waiting for a connection to postgresql failed after <time> (Timeout(Pool)) db.system.name="postgresql" outcome="failed" error.type=Timeout(Pool) elapsed_seconds=<time>"#,
    ),
    (
        Level::Warn,
        "rupa::statement",
        r#"slow raw on postgresql took <time>: SELECT $1 db.system.name="postgresql" db.operation.name="raw" db.query.text="SELECT $1" outcome="succeeded" elapsed_seconds=<time> slow=true"#,
    ),
    (
        Level::Warn,
        "rupa::statement",
        r#"raw on postgresql failed after <time> (Other) db.system.name="postgresql" db.operation.name="raw" outcome="failed" error.type=Other elapsed_seconds=<time> slow=false"#,
    ),
    (
        Level::Warn,
        "rupa::fetch",
        r#"reading more rows of raw on postgresql failed (Other): SELECT $1 db.system.name="postgresql" db.operation.name="raw" db.query.text="SELECT $1" outcome="failed" error.type=Other"#,
    ),
    (
        Level::Debug,
        "rupa::transaction",
        r#"savepoint 1 on postgresql committed after <time> db.system.name="postgresql" depth=1 outcome="committed" elapsed_seconds=<time>"#,
    ),
    (
        Level::Warn,
        "rupa::transaction",
        r#"transaction on postgresql failed to commit after <time> (Other) db.system.name="postgresql" depth=0 outcome="failed" failed_step="commit" error.type=Other elapsed_seconds=<time>"#,
    ),
    (
        Level::Debug,
        "rupa::migration",
        r#"drop_table on postgresql took <time> db.system.name="postgresql" kind="drop_table" outcome="succeeded" elapsed_seconds=<time>"#,
    ),
    (
        Level::Warn,
        "rupa::migration",
        r#"undo of migration 0012 of app on postgresql failed after <time> (Other) db.system.name="postgresql" stream="app" version=0012 direction="undo" outcome="failed" error.type=Other elapsed_seconds=<time>"#,
    ),
    (
        Level::Warn,
        "rupa::migration",
        r#"migration run revert of app on postgresql failed after <time> (Other) db.system.name="postgresql" stream="app" command="revert" outcome="failed" error.type=Other elapsed_seconds=<time>"#,
    ),
];

/// What [`work`] adds to, whoever else listens.
#[cfg(feature = "metrics")]
const SERIES: [&str; 14] = [
    r#"histogram rupa_connection_open_duration_seconds{dialect="postgresql",outcome="failed"}"#,
    r#"histogram rupa_pool_acquire_duration_seconds{dialect="postgresql",outcome="succeeded"}"#,
    r#"histogram rupa_pool_acquire_duration_seconds{dialect="postgresql",outcome="failed"}"#,
    r#"counter rupa_pool_timeouts_total{dialect="postgresql"}"#,
    r#"histogram rupa_statement_duration_seconds{dialect="postgresql",operation="raw",outcome="succeeded"}"#,
    r#"histogram rupa_statement_duration_seconds{dialect="postgresql",operation="raw",outcome="failed"}"#,
    r#"counter rupa_fetch_failures_total{dialect="postgresql",operation="raw"}"#,
    r#"counter rupa_transactions_total{dialect="postgresql",kind="savepoint",outcome="committed",failed_step="none"}"#,
    r#"histogram rupa_transaction_duration_seconds{dialect="postgresql",kind="savepoint",outcome="committed"}"#,
    r#"counter rupa_transactions_total{dialect="postgresql",kind="transaction",outcome="failed",failed_step="commit"}"#,
    r#"histogram rupa_transaction_duration_seconds{dialect="postgresql",kind="transaction",outcome="failed"}"#,
    r#"histogram rupa_schema_change_duration_seconds{dialect="postgresql",kind="drop_table",outcome="succeeded"}"#,
    r#"histogram rupa_migration_duration_seconds{dialect="postgresql",direction="undo",outcome="failed"}"#,
    r#"histogram rupa_migration_run_duration_seconds{dialect="postgresql",command="revert",outcome="failed"}"#,
];

/// A statement's error, of which only the kind is reported.
#[derive(Debug, thiserror::Error)]
#[error("postgres://ada:secret@db.internal refused the value 42")]
struct Failed;

impl From<rupa_core::error::ResultError> for Failed {
    fn from(_: rupa_core::error::ResultError) -> Self {
        Self
    }
}

impl ExecError for Failed {
    fn result_error(&self) -> Option<&rupa_core::error::ResultError> {
        None
    }
}

/// A pool that had no free connection in time.
struct NoneFree;

impl Failure for NoneFree {
    fn failure_kind(&self) -> ErrorKind {
        ErrorKind::Timeout(TimeoutKind::Pool)
    }
}

/// Every kind of event: a refused connection; a pool that hands out a
/// connection, which is only counted, and one that has none; a transaction that fails to
/// commit, with a slow and a failed statement, a broken stream and a
/// savepoint; and a run whose migration fails after a schema change.
fn work() {
    let query = raw().sql("SELECT 1").rows::<i64>();
    let text = Arc::from("SELECT $1");
    let info = |sql| StatementInfo::new(DIALECT, query.statement(), sql);
    let run = MigrationRun::new(DIALECT, Some("app"), MigrationCommand::Revert);
    let version = MigrationVersion::new(12, 4);
    let migration = MigrationInfo::new(DIALECT, "app", version, MigrationDirection::Undo);
    let drop_table = SchemaOp::DropTable(TableRef::new("made_at_run_time"));

    let connected = Work::Connection(DIALECT).now(|| Err::<(), _>(Failed));
    let checked_out = Work::Checkout(DIALECT).now(|| Ok::<_, Failed>(()));
    let timed_out = Work::Checkout(DIALECT).now(|| Err::<(), _>(NoneFree));
    let mut transaction = TransactionGuard::open(DIALECT, 0);

    transaction.within(|| {
        let slow = Some(Duration::ZERO).into();
        let slow = now(info(SqlText::Fixed(&text)), slow, || Ok::<_, Failed>(()));
        let failed = now(info(SqlText::Runtime), None.into(), || Err::<(), _>(Failed));

        assert!(slow.is_ok() && failed.is_err());
        Fetches::of(info(SqlText::Fixed(&text)), &text).failed(&Failed);
        TransactionGuard::open(DIALECT, 1).committed();
    });
    transaction.failed(TransactionStep::Commit, &Failed);

    let migrated = Work::MigrationRun(run).now(|| {
        Work::Migration(migration).now(|| {
            Work::SchemaChange(SchemaChange::of(DIALECT, &drop_table))
                .now(|| Ok::<_, Failed>(()))?;

            Err::<(), _>(Failed)
        })
    });

    assert!(connected.is_err() && migrated.is_err());
    assert!(checked_out.is_ok() && timed_out.is_err());
}

/// `text` with `<time>` for each duration in it.
fn timeless(text: &str) -> String {
    let mut before = "";
    let words: Vec<_> = text
        .split(' ')
        .map(|word| {
            let timed = matches!(before, "took" | "after");

            before = word;

            match word.strip_suffix(':') {
                Some(_) if timed => "<time>:",
                None if timed => "<time>",
                _ if word.starts_with("elapsed_seconds=") => "elapsed_seconds=<time>",
                _ => word,
            }
        })
        .collect();

    words.join(" ")
}

#[test]
fn each_event_is_written_once() {
    let logged = logged_during(work);
    let texts: Vec<_> = logged.iter().map(|record| timeless(&record.text)).collect();
    let seen: Vec<_> = logged
        .iter()
        .zip(&texts)
        .map(|(record, text)| (record.level, record.target.as_str(), text.as_str()))
        .collect();

    assert_eq!(seen, RECORDS);

    #[cfg(feature = "metrics")]
    each_event_is_counted_beside_its_record(RECORDS.len());
    #[cfg(feature = "tracing")]
    a_subscriber_takes_over();
    #[cfg(all(feature = "tracing", feature = "metrics"))]
    each_event_is_counted_beside_its_record(0);
}

/// Counts [`work`] with a recorder, while the logger gets `records` of it.
#[cfg(feature = "metrics")]
fn each_event_is_counted_beside_its_record(records: usize) {
    let mut logged = Vec::new();
    let recorded = recorder::recorded_during(|| logged = logged_during(work));

    assert_eq!(recorder::series(&recorded), SERIES);
    assert_eq!(logged.len(), records);
}

/// Once a subscriber is set, it gets each event once, in the span of its work
/// if that has one, and the logger nothing, also after the subscriber is gone.
#[cfg(feature = "tracing")]
fn a_subscriber_takes_over() {
    let capture = subscriber::Capture::new(tracing::Level::TRACE);
    let subscribed = logged_during(|| capture.during(work));
    let afterwards = logged_during(work);

    assert!(subscribed.is_empty(), "{subscribed:?}");
    assert!(afterwards.is_empty(), "{afterwards:?}");

    let log = capture.log();
    let spans: Vec<_> = log
        .spans
        .iter()
        .map(|span| (span.name, span.parent))
        .collect();
    let events: Vec<_> = log
        .events
        .iter()
        .map(|event| (event.level.as_str(), event.target.as_str()))
        .collect();
    let parents: Vec<_> = log.events.iter().map(|event| event.parent).collect();

    assert_eq!(
        spans,
        [
            ("connect", None),
            ("transaction", None),
            ("statement", Some(1)),
            ("statement", Some(1)),
            ("transaction", Some(1)),
            ("migration_run", None),
            ("migration", Some(5)),
            ("schema_change", Some(6)),
        ]
    );
    assert_eq!(
        events,
        RECORDS.map(|(level, target, _)| (level.as_str(), target))
    );
    assert_eq!(
        parents,
        [
            Some(0),
            None,
            Some(2),
            Some(3),
            Some(1),
            Some(4),
            Some(1),
            Some(7),
            Some(6),
            Some(5)
        ],
        "each event is in the span of its work"
    );
    assert_eq!(log.events[2].field("slow"), Some("true"));
    assert!(log.entered.is_empty());
}
