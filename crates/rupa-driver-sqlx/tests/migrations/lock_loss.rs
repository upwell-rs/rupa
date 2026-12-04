//! A body that releases the server lock the runner holds: the check before
//! completion refuses to record it, and the session is poisoned.

use rupa::Execute as _;
use rupa::migrate::asynchronous::{Migration, Session};
use rupa::migrate::{Catalog, Policy, StateError, VersionScheme};
use rupa_conformance::migrations::asynchronous::{Harness, Target};
use rupa_conformance::migrations::fixture::{Body, with_policy};
use rupa_driver_sqlx::{Backend, SqlxError, SqlxExecutor};
use rupa_migrate::protocol::asynchronous::Io;

use super::Sqlx;

/// Runs `escape`, which creates table `marker` and then releases every lock
/// of the session, under `policy` on a reset target. `kept` says whether
/// `marker` survives the refused completion: it does where DDL autocommits.
pub(crate) fn run<DB: Backend>(
    target: &mut Sqlx<DB>,
    escape: &'static str,
    policy: Policy,
    kept: bool,
) where
    SqlxExecutor<DB>:
        Session + Io<Error = SqlxError> + rupa::asynchronous::Executor<Error = SqlxError>,
    Body: Migration<SqlxExecutor<DB>>,
{
    let entries = [with_policy("1", escape, policy)];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &entries).expect("valid catalog");

    eprintln!("migration lock loss poisons instead of completing");
    target.reset();

    let mut session = target.connect();
    let applied = target.block_on(session.apply(&catalog));
    let reused = target.block_on(
        rupa::raw()
            .sql("SELECT 1")
            .execute::<u64>()
            .execute(&session),
    );

    assert!(
        applied.is_err(),
        "the body passes the grammar, the lock check refuses completion"
    );
    assert!(
        matches!(reused, Err(SqlxError::Migration(StateError::Poisoned))),
        "the session that lost its lock refuses further use: {reused:?}"
    );
    assert_eq!(target.table_exists("marker"), kept);
    assert_eq!(
        target.count(
            "SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'applied'"
        ),
        0,
        "nothing is recorded as applied"
    );
    assert_eq!(
        target.count(
            "SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'running'"
        ),
        1,
        "the attempt stays for recovery"
    );
}
