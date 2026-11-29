//! Runs the shared migration cases and Postgres-specific migration behaviour
//! against a real Postgres in Docker: one container, reset between cases.
//! Every statement and the suite as a whole are bounded, so a session that
//! keeps a lock fails the waiting case instead of hanging the binary.

mod postgres_cases;

use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::Duration;

use rupa_conformance::migrations::asynchronous::{self, Blocked};
use rupa_conformance::migrations::sync::{self, Harness, Target};
use rupa_driver_postgres::PgExecutor;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::SyncRunner;

/// Server-side bound on every statement of the suite, lock waits included.
/// A session left holding the target's advisory lock or a relation lock, or
/// a backend the server has not yet ended, then fails the waiting statement
/// with SQLSTATE 57014 instead of hanging until nextest's terminate-after.
const STATEMENT_TIMEOUT: &str = "30s";

/// How long the whole suite may run before the harness prints what the
/// server's sessions are doing and aborts; well inside nextest's 600 s, and
/// several times a run on a loaded machine (16 s alone, 45 s in a full run).
const SUITE_DEADLINE: Duration = Duration::from_secs(300);

/// The `public` schema of a disposable Postgres database.
struct Pg {
    url: String,
}

impl Pg {
    fn client(&self) -> postgres::Client {
        postgres::Client::connect(&self.url, postgres::NoTls).expect("connect")
    }
}

impl Harness for Pg {
    type Session = PgExecutor;

    fn connect(&self) -> PgExecutor {
        PgExecutor::new(self.client()).with_migration_lock_timeout(Duration::from_millis(250))
    }
}

impl Target for Pg {
    fn reset(&mut self) {
        self.execute("DROP SCHEMA IF EXISTS public, tenant CASCADE; CREATE SCHEMA public;");
    }

    fn execute(&self, sql: &str) {
        self.client().batch_execute(sql).expect("setup SQL");
    }

    fn count(&self, sql: &str) -> i64 {
        self.client()
            .query_one(sql, &[])
            .expect("inspection count")
            .get(0)
    }

    fn table_exists(&self, name: &str) -> bool {
        self.client()
            .query_one(
                "SELECT to_regclass('public.' || quote_ident($1)) IS NOT NULL",
                &[&name],
            )
            .expect("schema inspection")
            .get(0)
    }

    fn forbidden_scripts(&self) -> &'static [&'static str] {
        &[
            "CREATE TABLE marker(id INTEGER); SET search_path = pg_catalog;",
            "CREATE TABLE marker(id INTEGER); RESET ALL;",
            "CREATE TABLE marker(id INTEGER); DISCARD ALL;",
            "CREATE TABLE marker(id INTEGER); SELECT pg_advisory_unlock_all();",
            "CREATE TABLE marker(id INTEGER); COPY marker FROM STDIN;",
            "CREATE TABLE marker(id INTEGER); PREPARE TRANSACTION 'escape';",
        ]
    }

    fn outside_transaction_script(&self) -> &'static str {
        "CREATE INDEX CONCURRENTLY notes_title ON notes (title); CREATE INDEX CONCURRENTLY notes_id ON notes (id);"
    }
}

/// Prints every other session of the target, what it waits on and which
/// sessions block it, and the locks they hold or await.
fn report_sessions(url: &str) {
    const SESSIONS: &str = "
        SELECT format('pid %s %s for %s, waiting on %s, blocked by %s: %s',
                      pid, state, now() - state_change,
                      coalesce(wait_event_type || '/' || wait_event, 'nothing'),
                      pg_blocking_pids(pid), left(query, 200))
        FROM pg_stat_activity
        WHERE backend_type = 'client backend' AND pid <> pg_backend_pid()";
    const LOCKS: &str = "
        SELECT format('pid %s %s %s %s on %s', pid,
                      CASE WHEN granted THEN 'holds' ELSE 'awaits' END, mode, locktype,
                      coalesce(relation::regclass::text, concat_ws(':', classid, objid, objsubid)))
        FROM pg_locks
        WHERE pid <> pg_backend_pid() AND locktype <> 'virtualxid'";

    let mut client = match postgres::Client::connect(url, postgres::NoTls) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("  cannot connect to report sessions: {error}");

            return;
        }
    };

    for sql in [SESSIONS, LOCKS] {
        match client.query(sql, &[]) {
            Ok(rows) => rows
                .iter()
                .for_each(|row| eprintln!("  {}", row.get::<_, String>(0))),
            Err(error) => eprintln!("  cannot report: {error}"),
        }
    }
}

/// Aborts the process once the suite outlives [`SUITE_DEADLINE`], after
/// reporting the target's sessions, so a hang names the blocked statement
/// and its blocker instead of ending in a bare nextest timeout. Dropping the
/// returned sender, as the suite ends or unwinds, disarms it.
fn watchdog(url: String) -> mpsc::Sender<()> {
    let (armed, expired) = mpsc::channel::<()>();

    thread::spawn(move || {
        if let Err(RecvTimeoutError::Timeout) = expired.recv_timeout(SUITE_DEADLINE) {
            eprintln!(
                "postgres migrations still running after {SUITE_DEADLINE:?}; sessions of the target:"
            );
            report_sessions(&url);
            std::process::abort();
        }
    });

    armed
}

#[test]
fn migrations() {
    let node = Postgres::default()
        .start()
        .expect("start postgres container");
    let mut pg = Pg {
        url: format!(
            "postgres://postgres:postgres@{}:{}/postgres?connect_timeout=30&options=-c%20statement_timeout%3D{STATEMENT_TIMEOUT}",
            node.get_host().expect("container host"),
            node.get_host_port_ipv4(5432).expect("container port")
        ),
    };
    let _watchdog = watchdog(pg.url.clone());

    sync::run(&mut pg);

    let mut blocked = Blocked(pg);

    asynchronous::run(&mut blocked);
    postgres_cases::run(&mut blocked.0);
}
