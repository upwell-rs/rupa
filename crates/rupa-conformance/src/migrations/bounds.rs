//! Deadlines for the Docker-backed PostgreSQL migration suites. Each suite
//! runs every case inside one test against one container, so a wait without
//! a deadline would spend nextest's whole budget and report nothing. Every
//! statement is bounded on the server, and the suite as a whole by a
//! [`Watchdog`] that reports what the server is waiting on before it aborts.

use std::fmt::Display;
use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::Duration;

/// How long a whole suite may run before its [`Watchdog`] aborts: well
/// inside nextest's 600 s, and several times a run on a loaded machine.
pub const SUITE_DEADLINE: Duration = Duration::from_secs(300);

/// Every other client session of the database, with its state, wait event,
/// blockers and query, one text row each.
pub const POSTGRES_SESSIONS: &str = "
    SELECT format('pid %s %s for %s, waiting on %s, blocked by %s: %s',
                  pid, state, now() - state_change,
                  coalesce(wait_event_type || '/' || wait_event, 'nothing'),
                  pg_blocking_pids(pid), left(query, 200))
    FROM pg_stat_activity
    WHERE backend_type = 'client backend' AND pid <> pg_backend_pid()";

/// Every lock other sessions hold or await, one text row each.
pub const POSTGRES_LOCKS: &str = "
    SELECT format('pid %s %s %s %s on %s', pid,
                  CASE WHEN granted THEN 'holds' ELSE 'awaits' END, mode, locktype,
                  coalesce(relation::regclass::text, concat_ws(':', classid, objid, objsubid)))
    FROM pg_locks
    WHERE pid <> pg_backend_pid() AND locktype <> 'virtualxid'";

/// The `postgres` database of a test container at `host`:`port`, with a
/// 30 s `connect_timeout`, and a 30 s `statement_timeout` and no JIT on every
/// session. JIT is on by default before PostgreSQL 19, and 15 spends over a
/// second compiling the catalog query of each schema read, so the reads of one
/// suite outlast [`SUITE_DEADLINE`].
/// The statement timeout bounds lock waits too: a session left holding the
/// target's advisory lock or a relation lock, or a backend the server has not
/// yet ended, fails the waiting statement with SQLSTATE 57014 instead of
/// hanging. sqlx ignores `connect_timeout` with a warning; the watchdog
/// bounds its connects.
pub fn postgres_url(host: impl Display, port: u16) -> String {
    format!(
        "postgres://postgres:postgres@{host}:{port}/postgres?connect_timeout=30&options=-c%20statement_timeout%3D30s%20-c%20jit%3Doff"
    )
}

/// Aborts the process once a suite outlives [`SUITE_DEADLINE`], after
/// printing its name and running `report`, so a hang names the blocked
/// statement and its blocker instead of ending in a bare nextest timeout.
/// Dropping it, as the suite ends or unwinds, disarms it.
///
/// Aborting skips the container's `Drop`, so a fired watchdog leaves the
/// suite's container running, as a nextest kill does. Ryuk reaps it where
/// enabled; otherwise list leftovers with
/// `docker ps -a --filter label=org.testcontainers.managed-by=testcontainers`
/// (or `podman ps -a …`) and remove them with `rm -f`.
#[must_use = "the watchdog disarms when dropped"]
pub struct Watchdog {
    _armed: mpsc::Sender<()>,
}

impl Watchdog {
    /// Arms a watchdog over `suite`; `report` prints the target's state,
    /// typically the rows of [`POSTGRES_SESSIONS`] and [`POSTGRES_LOCKS`] on
    /// a fresh connection.
    pub fn arm(suite: &'static str, report: impl FnOnce() + Send + 'static) -> Self {
        let (armed, expired) = mpsc::channel();

        thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = expired.recv_timeout(SUITE_DEADLINE) {
                eprintln!("{suite} still running after {SUITE_DEADLINE:?}; target state:");
                report();
                std::process::abort();
            }
        });

        Self { _armed: armed }
    }
}
