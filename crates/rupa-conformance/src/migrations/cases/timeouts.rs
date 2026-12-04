use std::time::{Duration, Instant};

use rupa::migrate::{Error, Recovery, RecoveryAction, RunError};
use rupa::{DialectId, ErrorKind, ExecError, Execute as _, TimeoutKind, raw};

use super::support::{dialect, history, script};
use super::{Harness, Recover, Session, catalog, versions};

/// How long a bounded run waits for another session's lock; MySQL rounds it
/// up to a second.
const LOCK_WAIT: Duration = Duration::from_millis(200);

/// How long a bounded run lets a statement run.
const STATEMENT: Duration = Duration::from_millis(500);

/// How long a competing session holds its lock or a body sleeps: well past
/// either limit, so only the limit can end the wait.
const HOLD: Duration = Duration::from_secs(4);

/// The session settings a run records into `seen`, by dialect: the lock
/// waits, then the statement limit. MySQL sessions set no statement limit,
/// so its `max_execution_time` must stay the connection's own.
fn settings(dialect: DialectId) -> Option<&'static str> {
    match dialect {
        DialectId::Postgres => Some(
            "SELECT pg_catalog.current_setting('lock_timeout'), pg_catalog.current_setting('statement_timeout')",
        ),
        DialectId::MySql => Some(
            "SELECT CONCAT(@@SESSION.lock_wait_timeout, '/', @@SESSION.innodb_lock_wait_timeout), CONCAT(@@SESSION.max_execution_time)",
        ),
        _ => None,
    }
}

/// A bounded connection to `h` on an engine whose competing sessions a
/// script can hold, or why the case is skipped.
fn bounded<H: Harness>(h: &H) -> Result<H::Session, &'static str> {
    if settings(dialect(h)).is_none() {
        return Err(
            "SQLite's writer lock cannot be held by a script; its driver tests busy_timeout",
        );
    }

    h.bounded(LOCK_WAIT, STATEMENT)
        .ok_or("the harness does not cover session timeouts")
}

/// The kind of the driver error a migration failed with, after checking
/// that `version` failed, and the attempt the failure left unresolved.
fn failure<E: ExecError>(
    result: Result<impl std::fmt::Debug, RunError<E, Error<E>>>,
    version: &str,
) -> (ErrorKind, Option<i64>) {
    match result {
        Err(RunError::Migration {
            version: failed,
            source: Error::Database(error),
            cleanup,
            ..
        }) => {
            assert_eq!(failed.to_string(), version);

            let unresolved = match cleanup.as_slice() {
                [] => None,
                [Error::Uncertain(attempt)] => Some(*attempt),
                other => panic!("only the timed-out attempt is unresolved: {other:?}"),
            };

            (error.kind(), unresolved)
        }
        other => panic!("{version} must fail with a driver error: {other:?}"),
    }
}

/// Records an unresolved attempt `restored`: a timed-out statement changed
/// nothing.
macro_rules! restore {
    ($h:expr, $catalog:expr, $attempt:expr) => {
        if let Some(attempt) = $attempt {
            let restored = Recovery::new(
                RecoveryAction::Restored(attempt),
                "the statement timed out before it changed anything",
            );

            wait!($h, $catalog.recover($h.connect(), &restored)).expect("the attempt is restored");
        }
    };
}

/// A bounded run sets its limits once it holds the target and restores the
/// connection's own when it releases it, so nothing leaks into what the
/// connection runs next.
pub(super) fn case_session_timeouts_bound_the_run_and_are_restored<H: Harness>(h: &mut H) {
    let mut session = match bounded(h) {
        Ok(session) => session,
        Err(reason) => return eprintln!("skipped: {reason}"),
    };
    let dialect = dialect(h);
    let (record, expected) = match dialect {
        DialectId::Postgres => (
            "INSERT INTO seen SELECT 'run', pg_catalog.current_setting('lock_timeout'), pg_catalog.current_setting('statement_timeout');",
            ("200ms", "500ms"),
        ),
        _ => (
            "INSERT INTO seen SELECT 'run', CONCAT(@@SESSION.lock_wait_timeout, '/', @@SESSION.innodb_lock_wait_timeout), CONCAT(@@SESSION.max_execution_time);",
            ("1/1", "0"),
        ),
    };
    let own = match dialect {
        DialectId::Postgres => [
            "INSERT INTO seen SELECT 'own', pg_catalog.current_setting('lock_timeout'), pg_catalog.current_setting('statement_timeout')",
            "INSERT INTO seen SELECT 'after', pg_catalog.current_setting('lock_timeout'), pg_catalog.current_setting('statement_timeout')",
        ],
        _ => [
            "INSERT INTO seen SELECT 'own', CONCAT(@@SESSION.lock_wait_timeout, '/', @@SESSION.innodb_lock_wait_timeout), CONCAT(@@SESSION.max_execution_time)",
            "INSERT INTO seen SELECT 'after', CONCAT(@@SESSION.lock_wait_timeout, '/', @@SESSION.innodb_lock_wait_timeout), CONCAT(@@SESSION.max_execution_time)",
        ],
    };
    let entries = [
        script::<H>(
            "1",
            "CREATE TABLE seen (stage VARCHAR(8), lock_wait VARCHAR(32), statement VARCHAR(32));",
        ),
        script::<H>("2", record),
    ];
    let first = catalog(&entries[..1]);
    let catalog = catalog(&entries);

    wait!(h, h.connect().apply(&first)).expect("the seen table");
    wait!(h, raw().sql(own[0]).execute::<u64>().execute(&session)).expect("the connection's own");

    let report = wait!(h, session.apply(&catalog)).expect("a bounded run");

    wait!(h, raw().sql(own[1]).execute::<u64>().execute(&session)).expect("after the run");

    assert_eq!(versions(&report), ["2"]);
    assert_eq!(
        h.count(&format!(
            "SELECT count(*) FROM seen WHERE stage = 'run' AND lock_wait = '{}' AND statement = '{}'",
            expected.0, expected.1
        )),
        1,
        "the run's statements see the configured limits"
    );
    assert_eq!(
        h.count(
            "SELECT count(*) FROM seen o JOIN seen a ON a.lock_wait = o.lock_wait AND a.statement = o.statement WHERE o.stage = 'own' AND a.stage = 'after'"
        ),
        1,
        "the connection's own limits are back after the run"
    );
    assert_eq!(
        h.count(
            "SELECT count(*) FROM seen o JOIN seen r ON r.lock_wait = o.lock_wait AND r.statement = o.statement WHERE o.stage = 'own' AND r.stage = 'run'"
        ),
        0,
        "the configured limits differ from the connection's own"
    );
}

/// A body that waits on a lock another session holds gives up after the
/// configured lock wait with a `Timeout(Lock)` driver error. The attempt
/// fails like any other body failure, and the run succeeds once the lock is
/// free.
pub(super) fn case_a_lock_wait_timeout_fails_the_attempt<H: Harness + Sync>(h: &mut H) {
    let session = match bounded(h) {
        Ok(session) => session,
        Err(reason) => return eprintln!("skipped: {reason}"),
    };
    let (hold, held) = match dialect(h) {
        DialectId::Postgres => (
            "BEGIN; LOCK TABLE notes IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(4); COMMIT;",
            "SELECT count(*) FROM pg_stat_activity WHERE wait_event = 'PgSleep'",
        ),
        _ => (
            "LOCK TABLES notes WRITE; DO SLEEP(4); UNLOCK TABLES;",
            "SELECT count(*) FROM information_schema.PROCESSLIST WHERE STATE = 'User sleep'",
        ),
    };
    let entries = [
        script::<H>("1", "CREATE TABLE notes (id INTEGER, title VARCHAR(20));"),
        script::<H>("2", "UPDATE notes SET title = title;"),
    ];
    let first = catalog(&entries[..1]);
    let both = catalog(&entries);

    wait!(h, h.connect().apply(&first)).expect("the notes table");

    let (result, elapsed) = std::thread::scope(|scope| {
        let holder = scope.spawn(|| h.execute(hold));
        let deadline = Instant::now() + HOLD;

        while h.count(held) == 0 {
            assert!(
                Instant::now() < deadline,
                "the competing session holds its lock"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        let mut session = session;
        let started = Instant::now();
        let result = wait!(h, session.apply(&both));
        let elapsed = started.elapsed();

        holder.join().expect("the competing session commits");

        (result, elapsed)
    });

    assert!(
        elapsed < HOLD - Duration::from_secs(1),
        "the wait gave up after {elapsed:?}"
    );

    let (kind, unresolved) = failure(result, "2");

    assert_eq!(kind, ErrorKind::Timeout(TimeoutKind::Lock));
    assert_eq!(history(h), ["1"]);
    restore!(h, both, unresolved);

    let report = wait!(h, h.connect().apply(&both)).expect("the lock is free");

    assert_eq!(versions(&report), ["2"]);
}

/// A body statement that runs past the configured limit is cancelled with a
/// `Timeout(Statement)` driver error, and the attempt fails like any other
/// body failure. PostgreSQL only: MySQL's `max_execution_time` bounds
/// read-only `SELECT`s, not DDL or writes, so its sessions set no limit.
pub(super) fn case_a_statement_timeout_fails_the_attempt<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return eprintln!("skipped: only PostgreSQL sessions bound every statement");
    }

    let mut session = match bounded(h) {
        Ok(session) => session,
        Err(reason) => return eprintln!("skipped: {reason}"),
    };
    let slow = "SELECT pg_sleep(4);";
    let entries = [
        script::<H>(
            "1",
            "CREATE TABLE marker (id INTEGER); INSERT INTO marker VALUES (1);",
        ),
        script::<H>("2", slow),
    ];
    let catalog = catalog(&entries);
    let started = Instant::now();
    let result = wait!(h, session.apply(&catalog));

    assert!(
        started.elapsed() < HOLD - Duration::from_secs(1),
        "the statement was cancelled after {:?}",
        started.elapsed()
    );

    let (kind, unresolved) = failure(result, "2");

    assert_eq!(kind, ErrorKind::Timeout(TimeoutKind::Statement));
    assert_eq!(history(h), ["1"]);
    assert_eq!(
        h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'failed'"),
        i64::from(unresolved.is_none()),
        "a transactional attempt is journaled failed"
    );
    restore!(h, catalog, unresolved);
}
