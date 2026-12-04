use rupa::Execute as _;
use rupa::migrate::sync::Session;
use rupa::migrate::{Catalog, Error, Policy, RunError, StateError, VersionScheme};
use rupa_conformance::migrations::fixture::{Interrupted, body};
use rupa_driver_rusqlite::SqliteError;
use rupa_migrate::protocol::sqlite;

use super::DatabaseFile;

#[test]
fn failed_commit_releases_sqlite_writer_lock_before_returning() {
    let file = DatabaseFile::new();
    let entries = [body(
        "1",
        "CREATE TABLE parents(id INTEGER PRIMARY KEY); CREATE TABLE children(parent_id INTEGER REFERENCES parents(id) DEFERRABLE INITIALLY DEFERRED); INSERT INTO children VALUES (1);",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = file.session();
    connection
        .connection()
        .execute_batch("PRAGMA foreign_keys = ON")
        .expect("enforce deferred constraint");
    let mut independent = file.session();
    independent
        .connection()
        .busy_timeout(std::time::Duration::ZERO)
        .expect("fail fast on locked writer");

    assert!(
        connection.apply(&catalog).is_err(),
        "deferred constraint fails at commit"
    );
    assert!(
        connection.connection().is_autocommit(),
        "failed completion must attempt rollback before returning"
    );
    independent
        .connection()
        .execute_batch("BEGIN IMMEDIATE; ROLLBACK")
        .expect("writer lock must be released even while failed connection is alive");
    assert!(
        connection
            .history()
            .expect("no committed migration")
            .is_empty()
    );
    assert!(
        matches!(
            rupa::raw()
                .sql("SELECT 1")
                .execute::<u64>()
                .execute(&connection),
            Err(SqliteError::Migration(StateError::Poisoned))
        ),
        "a poisoned migration connection refuses statements with a typed state error"
    );
}

#[test]
fn a_held_writer_lock_times_out_as_busy() {
    let file = DatabaseFile::new();
    let entries = [body("1", "CREATE TABLE notes(id INTEGER PRIMARY KEY);")];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut holder = file.session();
    let mut competitor = file
        .session()
        .with_migration_lock_timeout(std::time::Duration::from_millis(50));

    holder
        .connection()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the writer lock");

    let result = competitor.apply(&catalog);

    holder
        .connection()
        .execute_batch("ROLLBACK")
        .expect("release the writer lock");

    assert!(
        matches!(
            &result,
            Err(RunError::Infrastructure {
                source: Error::Busy,
                ..
            })
        ),
        "a writer lock held past the timeout is Busy, as on PostgreSQL and MySQL: {result:?}"
    );
    assert!(competitor.connection().is_autocommit());
}

/// The runner holds a durable claim, not the writer lock, between attempts,
/// so another connection can take the lock before an attempt begins.
#[test]
fn a_writer_lock_taken_between_attempts_times_out_as_busy() {
    let file = DatabaseFile::new();
    let mut runner = file
        .session()
        .with_migration_lock_timeout(std::time::Duration::from_millis(50));

    sqlite::sync::acquire(&mut runner, "primary", VersionScheme::Numbered)
        .expect("claim the target");

    let holder = file.connection();

    holder
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the writer lock");

    let begun = sqlite::sync::begin_migration(&mut runner, Policy::TransactionalRequired);

    holder
        .execute_batch("ROLLBACK")
        .expect("release the writer lock");
    sqlite::sync::release(&mut runner).expect("release the claim");

    assert!(matches!(begun, Err(Error::Busy)), "{begun:?}");
}

#[test]
fn names_merely_resembling_sqlite_internals_make_a_target_unmanaged() {
    let file = DatabaseFile::new();
    let entries = [body("1", "CREATE TABLE migration_body (id INTEGER);")];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    file.connection()
        .execute_batch("CREATE TABLE sqlitex_owned (id INTEGER)")
        .expect("user table with a sqlite-like prefix");

    assert!(matches!(
        file.session().apply(&catalog),
        Err(RunError::Infrastructure {
            source: Error::Unmanaged,
            ..
        })
    ));
}

#[test]
fn a_panicking_run_poisons_a_retained_session() {
    let file = DatabaseFile::new();
    let entries = [Interrupted];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut session = file.session();
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = session.apply(&catalog);
    }));

    assert!(interrupted.is_err());
    assert!(
        matches!(
            rupa::raw()
                .sql("SELECT 1")
                .execute::<u64>()
                .execute(&session),
            Err(SqliteError::Migration(StateError::Poisoned))
        ),
        "a retained session refuses use after a run unwound"
    );
}

#[test]
fn release_restores_the_connection_busy_timeout() {
    let target = DatabaseFile::new();
    let busy_timeout = |session: &mut rupa_driver_rusqlite::SqliteExecutor| -> i64 {
        session
            .connection()
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("busy_timeout")
    };

    let mut session = target.session();

    session
        .connection()
        .execute_batch("PRAGMA busy_timeout = 1234")
        .expect("application busy_timeout");
    session
        .acquire("primary", VersionScheme::Numbered)
        .expect("acquire");

    let during = busy_timeout(&mut session);

    session.release().expect("release");

    assert_eq!(during, 5000, "the runner waits its own lock timeout");
    assert_eq!(busy_timeout(&mut session), 1234);
}

/// The lock wait bounds each attempt's writer lock once the run owns the
/// target, well inside the lock timeout that bounded the first acquisition,
/// and release restores the connection's own `busy_timeout`.
#[test]
fn the_lock_wait_timeout_bounds_attempts_and_is_restored() {
    let target = DatabaseFile::new();
    let busy_timeout = |session: &mut rupa_driver_rusqlite::SqliteExecutor| -> i64 {
        session
            .connection()
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("busy_timeout")
    };
    let mut session = target
        .session()
        .with_migration_lock_wait_timeout(std::time::Duration::from_millis(50));
    let holder = target.connection();

    session
        .connection()
        .execute_batch("PRAGMA busy_timeout = 1234")
        .expect("application busy_timeout");
    session
        .acquire("primary", VersionScheme::Numbered)
        .expect("acquire");

    let during = busy_timeout(&mut session);

    holder
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the writer lock");

    let started = std::time::Instant::now();
    let begun = sqlite::sync::begin_migration(&mut session, Policy::TransactionalRequired);
    let waited = started.elapsed();

    holder
        .execute_batch("ROLLBACK")
        .expect("release the writer lock");
    session.release().expect("release");

    assert_eq!(during, 50, "the run waits its lock wait timeout");
    assert!(matches!(begun, Err(Error::Busy)), "{begun:?}");
    assert!(
        waited < std::time::Duration::from_secs(2),
        "the attempt gave up after {waited:?}, not the five-second lock timeout"
    );
    assert_eq!(busy_timeout(&mut session), 1234);
}
