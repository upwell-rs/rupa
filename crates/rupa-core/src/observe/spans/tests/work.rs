//! Connections, migrations, schema changes and the later rows of a stream.

use std::sync::Arc;

use tracing::Level;

use super::capture::Capture;
use crate::dialect::DialectId;
use crate::ir::TableRef;
use crate::observe::test_support::{Refused, info};
use crate::observe::{
    Fetches, MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, SqlText, Work,
};
use crate::schema::SchemaOp;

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
fn a_schema_change_belongs_to_its_migration_and_that_to_its_run() {
    let capture = Capture::new(Level::TRACE);
    let op = SchemaOp::DropTable(TableRef::new("made_at_run_time"));
    let run = MigrationRun::new(DIALECT, Some("app"), MigrationCommand::Revert);
    let version = MigrationVersion::new(12, 4);
    let migration = MigrationInfo::new(DIALECT, "app", version, MigrationDirection::Undo);

    capture
        .during(|| {
            Work::MigrationRun(run).now(|| {
                Work::Migration(migration).now(|| {
                    Work::SchemaChange(SchemaChange::of(DIALECT, &op)).now(|| Ok::<_, Refused>(()))
                })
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
    let text = Arc::from("SELECT $1");

    capture.during(|| {
        for sql in [SqlText::Fixed(&text), SqlText::Runtime] {
            let mut fetches = Fetches::of(info(sql), &text);

            fetches.failed(&Refused);
            fetches.failed(&Refused);
        }

        drop(Fetches::of(info(SqlText::Fixed(&text)), &text));
    });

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
