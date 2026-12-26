//! Connections, pools, migrations, schema changes and the later rows of a
//! stream.

use tracing::Level;

use super::capture::Capture;
use crate::dialect::DialectId;
use crate::observe::test_support::{
    NoneFree, Refused, fail_later_fetches, migration, run, schema_change,
};
use crate::observe::{MigrationCommand, MigrationDirection, MigrationVersion, Work};

const DIALECT: DialectId = DialectId::Postgres;

#[test]
fn a_failed_connection_is_a_warning_with_nothing_but_its_kind() {
    let capture = Capture::new(Level::TRACE);

    let refused = capture.during(|| Work::Connection(DIALECT).now(|| Err::<(), _>(Refused)));

    let log = capture.log();

    assert!(refused.is_err());
    assert_eq!((log.spans.len(), log.events.len()), (1, 1));
    assert_eq!(
        (log.spans[0].name, log.events[0].target.as_str()),
        ("connect", "rupa::connection")
    );
    assert_eq!(log.events[0].level, Level::WARN);

    for seen in [&log.spans[0], &log.events[0]] {
        assert_eq!(seen.field("db.system.name"), Some("postgresql"));
        assert_eq!(seen.field("outcome"), Some("failed"));
        assert_eq!(seen.field("error.type"), Some("Constraint(Unique)"));
    }

    assert!(!format!("{log:?}").contains("ada@example.org"));
}

#[test]
fn a_pool_timeout_is_a_warning_without_a_span() {
    let capture = Capture::new(Level::TRACE);

    capture.during(|| {
        let checkout = Work::Checkout(DIALECT);

        assert!(checkout.now(|| Ok::<_, Refused>(())).is_ok());
        assert!(checkout.now(|| Err::<(), _>(NoneFree)).is_err());
    });

    let log = capture.log();
    let [event] = &log.events[..] else {
        panic!("one event: {log:?}");
    };

    assert!(log.spans.is_empty());
    assert_eq!(
        (event.target.as_str(), event.level),
        ("rupa::pool", Level::WARN)
    );
    assert_eq!(event.field("db.system.name"), Some("postgresql"));
    assert_eq!(event.field("outcome"), Some("failed"));
    assert_eq!(event.field("error.type"), Some("Timeout(Pool)"));
    assert!(event.field("elapsed_seconds").is_some());
}

#[test]
fn a_schema_change_belongs_to_its_migration_and_that_to_its_run() {
    let capture = Capture::new(Level::TRACE);
    let version = MigrationVersion::new(12, 4);

    capture
        .during(|| {
            run(DIALECT, Some("app"), MigrationCommand::Revert).now(|| {
                migration(DIALECT, version, MigrationDirection::Undo)
                    .now(|| schema_change(DIALECT).now(|| Ok::<_, Refused>(())))
            })
        })
        .expect("it succeeds");

    let log = capture.log();
    let spans: Vec<_> = log
        .spans
        .iter()
        .map(|span| (span.name, span.parent))
        .collect();
    let events: Vec<_> = log.events.iter().map(|event| event.parent).collect();

    assert_eq!(
        spans,
        [
            ("migration_run", None),
            ("migration", Some(0)),
            ("schema_change", Some(1)),
        ]
    );
    assert_eq!(events, [Some(2), Some(1), Some(0)]);

    for seen in log.spans.iter().chain(&log.events) {
        assert_eq!(seen.target, "rupa::migration");
        assert_eq!(seen.level, Level::DEBUG);
        assert_eq!(seen.field("outcome"), Some("succeeded"));
    }

    for seen in [&log.spans[0], &log.events[2]] {
        assert_eq!(seen.field("command"), Some("revert"));
        assert_eq!(seen.field("stream"), Some("app"));
    }

    for seen in [&log.spans[1], &log.events[1]] {
        assert_eq!(seen.field("version"), Some("0012"));
        assert_eq!(seen.field("direction"), Some("undo"));
        assert_eq!(seen.field("stream"), Some("app"));
    }

    for seen in [&log.spans[2], &log.events[0]] {
        assert_eq!(seen.field("kind"), Some("drop_table"));
    }

    assert!(!format!("{log:?}").contains("made_at_run_time"));
}

#[test]
fn a_failed_later_fetch_is_one_warning_without_run_time_text() {
    let capture = Capture::new(Level::TRACE);

    capture.during(fail_later_fetches);

    let log = capture.log();
    let texts: Vec<_> = log
        .events
        .iter()
        .map(|event| event.field("db.query.text"))
        .collect();

    assert!(log.spans.is_empty());
    assert_eq!(texts, [Some("SELECT $1"), None]);

    for event in &log.events {
        assert_eq!(event.target, "rupa::fetch");
        assert_eq!(event.level, Level::WARN);
        assert_eq!(event.field("db.operation.name"), Some("raw"));
        assert_eq!(event.field("error.type"), Some("Constraint(Unique)"));
    }
}
