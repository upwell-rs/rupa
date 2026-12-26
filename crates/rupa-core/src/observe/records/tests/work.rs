//! The records of connections, pools, migrations, schema changes and the later
//! rows of a stream.

use std::future;
use std::pin::pin;

use log::Level;

use super::capture::{Logged, logged_during};
use super::expected::{ELAPSED, assert_hidden, ends, logged};
use crate::dialect::DialectId;
use crate::error::{ErrorKind, TimeoutKind};
use crate::exec::ExecError;
use crate::observe::event::End;
use crate::observe::records::Records;
use crate::observe::signals::emit;
use crate::observe::test_support::{
    Refused, fail_later_fetches, info, migration, poll, run, schema_change,
};
use crate::observe::{
    MigrationCommand, MigrationDirection, MigrationVersion, Report, Slow, SqlText, Work,
};

const DIALECT: DialectId = DialectId::Postgres;

fn revert(stream: Option<&str>) -> Work<'_> {
    run(DIALECT, stream, MigrationCommand::Revert)
}

fn undo() -> Work<'static> {
    let version = MigrationVersion::new(12, 4);

    migration(DIALECT, version, MigrationDirection::Undo)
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
            revert(Some("app")),
            "rupa::migration",
            "migration run revert of app on postgresql",
            r#"db.system.name="postgresql" stream="app" command="revert""#,
            Level::Warn,
        ),
        (
            revert(None),
            "rupa::migration",
            "migration run revert on postgresql",
            r#"db.system.name="postgresql" command="revert""#,
            Level::Warn,
        ),
        (
            undo(),
            "rupa::migration",
            "undo of migration 0012 of app on postgresql",
            r#"db.system.name="postgresql" stream="app" version=0012 direction="undo""#,
            Level::Warn,
        ),
        (
            schema_change(DIALECT),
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
fn only_a_checkout_whose_wait_ran_out_is_a_record() {
    let timed_out = End::Failed(ErrorKind::Timeout(TimeoutKind::Pool));
    let records = logged_during(|| {
        for end in [
            End::Succeeded,
            End::Failed(Refused.kind()),
            End::Cancelled,
            timed_out,
        ] {
            emit::<Records>(&Work::Checkout(DIALECT).ended(end, ELAPSED));
        }
    });

    assert_eq!(
        seen(&records),
        [(
            Level::Warn,
            "rupa::pool",
            concat!(
                "waiting for a connection to postgresql failed after 1.5s (Timeout(Pool))",
                r#" db.system.name="postgresql" outcome="failed" error.type=Timeout(Pool)"#,
                " elapsed_seconds=1.5",
            )
        )]
    );
}

#[test]
fn a_failed_later_fetch_is_one_warning() {
    let records = logged_during(fail_later_fetches);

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
        let migrated = revert(Some("app")).now(|| {
            undo().now(|| {
                schema_change(DIALECT).now(|| Ok::<_, Refused>(()))?;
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

    assert_eq!(
        ends(&records),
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

    assert_hidden(&records);
}
