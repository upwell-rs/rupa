//! Dropped async runs on sqlx: a caller that gives up mid-body leaves an
//! attempt for reconciliation, never a replay, and a retained session
//! refuses further use.

use std::time::Duration;

use rupa::migrate::asynchronous::{Apply, Migration, Session};
use rupa::migrate::{Catalog, Error, RunError, StateError, VersionScheme};
use rupa_conformance::migrations::asynchronous::{Harness, Target};
use rupa_conformance::migrations::fixture::{Body, with_policy};
use rupa_driver_sqlx::{Backend, SqlxError, SqlxExecutor};
use rupa_migrate::protocol::SqlState;
use rupa_migrate::protocol::asynchronous::Io;

use super::Sqlx;

/// How long the caller waits before dropping the run, well inside the body.
const GIVE_UP: Duration = Duration::from_millis(300);

/// Runs both cases, each on a reset target. `slow` creates table `lost`,
/// then keeps the server busy for about a second.
pub(crate) fn run<DB: Backend>(target: &mut Sqlx<DB>, slow: &'static str)
where
    SqlxExecutor<DB>: Session + Io<Error = SqlxError> + rupa::AsyncExecutor<Error = SqlxError>,
    Body: Migration<SqlxExecutor<DB>>,
{
    let entries = [with_policy(
        "1",
        slow,
        <SqlxExecutor<DB> as Session>::POLICIES[0],
    )];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &entries).expect("valid catalog");

    eprintln!("migration cancellation a dropped apply is reconciled, never replayed");
    target.reset();
    a_dropped_apply_is_reconciled_never_replayed(target, &catalog);

    eprintln!("migration cancellation a dropped apply poisons a retained session");
    target.reset();
    a_dropped_apply_poisons_a_retained_session(target, &catalog);
}

fn a_dropped_apply_is_reconciled_never_replayed<DB: Backend>(
    target: &Sqlx<DB>,
    catalog: &Catalog<'_, Body>,
) where
    SqlxExecutor<DB>: Session + Io<Error = SqlxError> + rupa::AsyncExecutor<Error = SqlxError>,
    Body: Migration<SqlxExecutor<DB>>,
{
    let session = target.connect();
    let abandoned =
        target.block_on(async { tokio::time::timeout(GIVE_UP, catalog.apply(session)).await });
    let competitor = target.block_on(catalog.apply(target.connect()));

    assert!(
        abandoned.is_err(),
        "the caller gave up mid-body: {abandoned:?}"
    );
    assert!(
        matches!(
            &competitor,
            Err(RunError::Infrastructure {
                source: Error::Busy
                    | Error::Reconciled(_)
                    | Error::Uncertain(_)
                    | Error::Blocked(_),
                ..
            })
        ) || writer_lock_timed_out(&competitor),
        "an abandoned run is never replayed in the same apply: {competitor:?}"
    );
    assert_eq!(
        target.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up'"),
        1,
        "only the abandoned attempt is journaled"
    );
}

/// Whether the run failed waiting for SQLite's writer lock (`SQLITE_BUSY`),
/// which the abandoned body still holds on sqlx's worker thread. SQLite
/// reports this as a database error, not `Error::Busy`.
fn writer_lock_timed_out<R, E: std::error::Error + SqlState, M: std::error::Error>(
    result: &Result<R, RunError<E, M>>,
) -> bool {
    matches!(
        result,
        Err(RunError::Infrastructure {
            source: Error::Database(error),
            ..
        }) if error.sqlstate().as_deref() == Some("5")
    )
}

fn a_dropped_apply_poisons_a_retained_session<DB: Backend>(
    target: &Sqlx<DB>,
    catalog: &Catalog<'_, Body>,
) where
    SqlxExecutor<DB>: Session + Io<Error = SqlxError> + rupa::AsyncExecutor<Error = SqlxError>,
    Body: Migration<SqlxExecutor<DB>>,
{
    let mut session = target.connect();
    let abandoned =
        target.block_on(async { tokio::time::timeout(GIVE_UP, session.apply(catalog)).await });
    let reused = target.block_on(
        rupa::raw()
            .sql("SELECT 1")
            .execute::<u64>()
            .execute(&session),
    );

    assert!(abandoned.is_err(), "the caller gave up mid-body");
    assert!(
        matches!(reused, Err(SqlxError::Migration(StateError::Poisoned))),
        "a retained session refuses use after an abandoned run: {reused:?}"
    );
    assert!(
        matches!(
            target.block_on(session.acquire("primary", VersionScheme::Numbered)),
            Err(Error::History(_))
        ),
        "it cannot start another run either"
    );
}
