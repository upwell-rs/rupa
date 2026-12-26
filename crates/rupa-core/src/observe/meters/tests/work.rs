//! What connections, checkouts and migrations add to.

use std::future;
use std::pin::pin;

use super::capture::{recorded_during, series};
use crate::dialect::DialectId;
use crate::observe::test_support::{NoneFree, Refused, migration, poll, run, schema_change};
use crate::observe::{MigrationCommand, MigrationDirection, MigrationVersion, Work};

const DIALECT: DialectId = DialectId::MySql;

/// Does `work` in each way it can end: it succeeds, fails and is cancelled.
fn end_each_way(work: Work<'_>) {
    let mut cancelled = Box::pin(work.awaited(future::pending::<Result<(), Refused>>()));

    assert!(work.now(|| Ok::<_, Refused>(())).is_ok());
    assert!(poll(pin!(work.awaited(async { Err::<(), _>(Refused) }))).is_ready());
    assert!(poll(cancelled.as_mut()).is_pending());
}

/// Checks that `work` is timed in the histogram `name` with `label`, if it has
/// one of its own, whichever way it ends.
fn assert_timed(work: Work<'_>, name: &str, label: &str) {
    let recorded = recorded_during(|| end_each_way(work));

    assert_eq!(
        series(&recorded),
        ["succeeded", "failed", "cancelled"].map(|outcome| format!(
            r#"histogram {name}{{dialect="mysql",{label}outcome="{outcome}"}}"#
        ))
    );
}

#[test]
fn opening_a_connection_is_timed() {
    assert_timed(
        Work::Connection(DIALECT),
        "rupa_connection_open_duration_seconds",
        "",
    );
}

#[test]
fn waiting_for_a_pool_is_timed_whichever_way_it_ends() {
    assert_timed(
        Work::Checkout(DIALECT),
        "rupa_pool_acquire_duration_seconds",
        "",
    );
}

#[test]
fn a_pool_timeout_is_a_failed_wait_and_counted() {
    let recorded = recorded_during(|| {
        assert!(
            Work::Checkout(DIALECT)
                .now(|| Err::<(), _>(NoneFree))
                .is_err()
        );
    });

    assert_eq!(
        series(&recorded),
        [
            r#"histogram rupa_pool_acquire_duration_seconds{dialect="mysql",outcome="failed"}"#,
            r#"counter rupa_pool_timeouts_total{dialect="mysql"}"#,
        ]
    );
}

#[test]
fn a_migration_command_is_timed_without_its_stream() {
    for command in [
        MigrationCommand::Apply,
        MigrationCommand::Revert,
        MigrationCommand::Recover,
        MigrationCommand::Adopt,
        MigrationCommand::Inspect,
        MigrationCommand::ReadSchema,
    ] {
        assert_timed(
            run(DIALECT, Some("app"), command),
            "rupa_migration_run_duration_seconds",
            &format!("command={:?},", command.as_str()),
        );
    }
}

#[test]
fn a_migration_is_timed_without_its_stream_and_version() {
    for direction in [MigrationDirection::Apply, MigrationDirection::Undo] {
        assert_timed(
            migration(DIALECT, MigrationVersion::new(12, 4), direction),
            "rupa_migration_duration_seconds",
            &format!("direction={:?},", direction.as_str()),
        );
    }
}

#[test]
fn a_schema_change_is_timed_without_what_it_changes() {
    assert_timed(
        schema_change(DIALECT),
        "rupa_schema_change_duration_seconds",
        r#"kind="drop_table","#,
    );
}
