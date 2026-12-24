//! Connections, migrations and schema changes: how each end is reported.

use std::future;
use std::pin::pin;
use std::task::Poll;

use super::recorder::{Recorder, Written};
use crate::dialect::DialectId;
use crate::ir::TableRef;
use crate::observe::event::Level;
use crate::observe::test_support::{Refused, poll};
use crate::observe::work::{Observed, run_now};
use crate::observe::{
    MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, Work,
};
use crate::schema::SchemaOp;

fn run() -> Work<'static> {
    Work::MigrationRun(MigrationRun::new(
        DialectId::Sqlite,
        Some("app"),
        MigrationCommand::Apply,
    ))
}

fn migration(direction: MigrationDirection) -> Work<'static> {
    let version = MigrationVersion::new(7, 4);

    Work::Migration(MigrationInfo::new(
        DialectId::Sqlite,
        "app",
        version,
        direction,
    ))
}

fn schema_change() -> Work<'static> {
    let op = SchemaOp::DropTable(TableRef::new("made_at_run_time"));

    Work::SchemaChange(SchemaChange::of(DialectId::Sqlite, &op))
}

fn written(level: Level, target: &'static str, text: &str, span: &str) -> Written {
    Written {
        level,
        target,
        text: text.to_owned(),
        spans: vec![span.to_owned()],
    }
}

#[test]
fn each_kind_of_work_has_its_own_span_target_and_text() {
    let cases = [
        (
            Work::Connection(DialectId::MySql),
            "rupa::connection",
            "connecting to mysql",
            "connect",
        ),
        (
            run(),
            "rupa::migration",
            "migration run apply of app on sqlite",
            "run apply",
        ),
        (
            migration(MigrationDirection::Undo),
            "rupa::migration",
            "undo of migration 0007 of app on sqlite",
            "migration 0007",
        ),
        (
            schema_change(),
            "rupa::migration",
            "drop_table on sqlite",
            "drop_table",
        ),
    ];

    for (work, target, text, span) in cases {
        let before = Recorder::written().len();
        let done = run_now::<Recorder, _, Refused>(work, || Ok(1));
        let refused = poll(pin!(Observed::<_, Recorder>::new(work, async {
            Err::<(), _>(Refused)
        })));

        assert!(matches!(done, Ok(1)));
        assert!(matches!(refused, Poll::Ready(Err(Refused))));
        assert_eq!(
            Recorder::written()[before..],
            [
                written(Level::Debug, target, &format!("{text} took <time>"), span),
                written(
                    Level::Warn,
                    target,
                    &format!("{text} failed after <time> (Constraint(Unique))"),
                    span
                ),
            ]
        );
    }
}

#[test]
fn a_connection_attempt_cancelled_in_flight_warns() {
    let connecting = Work::Connection(DialectId::MySql);

    {
        let mut attempt = pin!(Observed::<_, Recorder>::new(
            connecting,
            future::pending::<Result<(), Refused>>()
        ));

        assert!(poll(attempt.as_mut()).is_pending());
    }

    assert_eq!(
        Recorder::texts(),
        [(
            Level::Warn,
            "connecting to mysql cancelled after <time>".to_owned()
        )]
    );
}

#[test]
fn a_migration_cancelled_in_flight_ends_with_its_run_and_warns() {
    {
        let change =
            Observed::<_, Recorder>::new(schema_change(), future::pending::<Result<(), Refused>>());
        let migration = Observed::<_, Recorder>::new(migration(MigrationDirection::Apply), change);
        let mut run = pin!(Observed::<_, Recorder>::new(run(), migration));

        assert!(poll(run.as_mut()).is_pending());
        assert!(Recorder::entered().is_empty());
        assert!(Recorder::written().is_empty());
    }

    let ended = Recorder::texts();

    assert_eq!(Recorder::ended().len(), 3);
    assert!(ended.contains(&(
        Level::Debug,
        "drop_table on sqlite cancelled after <time>".to_owned()
    )));
    assert!(ended.contains(&(
        Level::Warn,
        "apply of migration 0007 of app on sqlite cancelled after <time>".to_owned()
    )));
    assert!(ended.contains(&(
        Level::Warn,
        "migration run apply of app on sqlite cancelled after <time>".to_owned()
    )));
}
