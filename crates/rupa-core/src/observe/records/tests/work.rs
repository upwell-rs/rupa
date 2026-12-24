//! The records of connections, migrations, schema changes and the later rows
//! of a stream.

use std::future;
use std::pin::pin;
use std::sync::Arc;

use log::Level;

use super::capture::{Logged, logged_during};
use super::{ELAPSED, logged};
use crate::dialect::DialectId;
use crate::exec::ExecError;
use crate::ir::TableRef;
use crate::observe::event::End;
use crate::observe::records::Records;
use crate::observe::signals::emit;
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::{
    Fetches, MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    Report, SchemaChange, Slow, SqlText, Work,
};
use crate::schema::SchemaOp;

const DIALECT: DialectId = DialectId::Postgres;
/// What the errors, scripts and schema changes of these tests hold, which no
/// record may.
const SECRETS: [&str; 5] = [
    "ada@example.org",
    "already exists",
    "made_at_run_time",
    "SELECT",
    "db.query.text",
];

fn run(stream: Option<&str>) -> Work<'_> {
    Work::MigrationRun(MigrationRun::new(DIALECT, stream, MigrationCommand::Revert))
}

fn migration() -> Work<'static> {
    let version = MigrationVersion::new(12, 4);

    Work::Migration(MigrationInfo::new(
        DIALECT,
        "app",
        version,
        MigrationDirection::Undo,
    ))
}

fn schema_change() -> Work<'static> {
    let op = SchemaOp::DropTable(TableRef::new("made_at_run_time"));

    Work::SchemaChange(SchemaChange::of(DIALECT, &op))
}

/// The level, target and text of each record.
fn seen(records: &[Logged]) -> Vec<(Level, &str, &str)> {
    records
        .iter()
        .map(|record| (record.level, record.target.as_str(), record.text.as_str()))
        .collect()
}

#[test]
fn each_kind_of_work_is_one_record_with_its_fields() {
    let cases = [
        (
            Work::Connection(DIALECT),
            "rupa::connection",
            "connecting to postgresql",
            r#"db.system.name="postgresql""#,
            Level::Warn,
        ),
        (
            run(Some("app")),
            "rupa::migration",
            "migration run revert of app on postgresql",
            r#"db.system.name="postgresql" stream="app" command="revert""#,
            Level::Warn,
        ),
        (
            run(None),
            "rupa::migration",
            "migration run revert on postgresql",
            r#"db.system.name="postgresql" command="revert""#,
            Level::Warn,
        ),
        (
            migration(),
            "rupa::migration",
            "undo of migration 0012 of app on postgresql",
            r#"db.system.name="postgresql" stream="app" version=0012 direction="undo""#,
            Level::Warn,
        ),
        (
            schema_change(),
            "rupa::migration",
            "drop_table on postgresql",
            r#"db.system.name="postgresql" kind="drop_table""#,
            Level::Debug,
        ),
    ];

    for (work, target, what, fields, interrupted) in cases {
        let ends = [
            (
                End::Succeeded,
                Level::Debug,
                "took 1.5s",
                r#"outcome="succeeded""#,
            ),
            (
                End::Failed(Refused.kind()),
                Level::Warn,
                "failed after 1.5s (Constraint(Unique))",
                r#"outcome="failed" error.type=Constraint(Unique)"#,
            ),
            (
                End::Cancelled,
                interrupted,
                "cancelled after 1.5s",
                r#"outcome="cancelled""#,
            ),
        ];

        for (end, level, how, outcome) in ends {
            let records = logged_during(|| emit::<Records>(&work.ended(end, ELAPSED)));
            let text = format!("{what} {how} {fields} {outcome} elapsed_seconds=1.5");

            assert_eq!(records, [logged(level, target, text)]);
        }
    }
}

#[test]
fn a_failed_later_fetch_is_one_warning() {
    let text = Arc::from("SELECT $1");

    let records = logged_during(|| {
        for sql in [SqlText::Fixed(&text), SqlText::Runtime] {
            let mut fetches = Fetches::of(info(sql), &text);

            fetches.failed(&Refused);
            fetches.failed(&Refused);
        }

        drop(Fetches::of(info(SqlText::Fixed(&text)), &text));
    });

    assert_eq!(
        seen(&records),
        [
            (
                Level::Warn,
                "rupa::fetch",
                concat!(
                    "reading more rows of raw on postgresql failed (Constraint(Unique))",
                    r#": SELECT $1 db.system.name="postgresql" db.operation.name="raw""#,
                    r#" db.query.text="SELECT $1" outcome="failed""#,
                    " error.type=Constraint(Unique)",
                )
            ),
            (
                Level::Warn,
                "rupa::fetch",
                concat!(
                    "reading more rows of raw on postgresql failed (Constraint(Unique))",
                    r#" db.system.name="postgresql" db.operation.name="raw""#,
                    r#" outcome="failed" error.type=Constraint(Unique)"#,
                )
            ),
        ]
    );
}

#[test]
fn work_is_logged_without_messages_migration_sql_or_names() {
    let records = logged_during(|| {
        let connected = Work::Connection(DIALECT).now(|| Err::<(), _>(Refused));
        let migrated = run(Some("app")).now(|| {
            migration().now(|| {
                schema_change().now(|| Ok::<_, Refused>(()))?;
                Report::WithoutText.now(
                    info(SqlText::Fixed("SELECT $1")),
                    Slow::default(),
                    || Ok::<_, Refused>(()),
                )?;

                Work::script(DIALECT, Slow::default()).now(|| Err::<(), _>(Refused))
            })
        });

        {
            let mut cancelled =
                pin!(Work::Connection(DIALECT).awaited(future::pending::<Result<(), Refused>>()));

            assert!(poll(cancelled.as_mut()).is_pending());
        }

        assert!(connected.is_err() && migrated.is_err());
    });
    let ends: Vec<_> = records
        .iter()
        .map(|record| (record.level, record.target.as_str()))
        .collect();

    assert_eq!(
        ends,
        [
            (Level::Warn, "rupa::connection"),
            (Level::Debug, "rupa::migration"),
            (Level::Debug, "rupa::statement"),
            (Level::Warn, "rupa::statement"),
            (Level::Warn, "rupa::migration"),
            (Level::Warn, "rupa::migration"),
            (Level::Warn, "rupa::connection"),
        ]
    );

    for record in &records {
        for secret in SECRETS {
            assert!(!record.text.contains(secret), "{secret} in {}", record.text);
        }
    }
}
