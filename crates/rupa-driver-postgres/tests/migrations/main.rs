//! Runs the shared migration cases and Postgres-specific migration behaviour
//! against a real Postgres in Docker. The sync and the async contracts are
//! separate tests, each with its own container, reset between cases, so each
//! has the whole suite deadline. Every statement and each test as a whole are
//! bounded ([`bounds`]), so a session that keeps a lock fails the waiting
//! case instead of hanging the binary.

mod postgres_cases;

use std::time::Duration;

use rupa_conformance::migrations::asynchronous::{self, Blocked};
use rupa_conformance::migrations::bounds::{self, Watchdog};
use rupa_conformance::migrations::sync::{self, Harness, Target};
use rupa_driver_postgres::PgExecutor;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::SyncRunner;

/// The `public` schema of a disposable Postgres database.
struct Pg {
    url: String,
}

impl Pg {
    fn client(&self) -> postgres::Client {
        postgres::Client::connect(&self.url, postgres::NoTls).expect("connect")
    }

    /// The server's (major, minor) version.
    fn version(&self) -> (u32, u32) {
        let text: String = self
            .client()
            .query_one("SHOW server_version", &[])
            .expect("server version")
            .get(0);

        rupa_conformance::images::version(&text).expect("a numbered server version")
    }
}

impl Harness for Pg {
    type Session = PgExecutor;

    fn connect(&self) -> PgExecutor {
        PgExecutor::new(self.client()).with_migration_lock_timeout(Duration::from_millis(250))
    }

    fn bounded(&self, lock_wait: Duration, statement: Duration) -> Option<PgExecutor> {
        Some(
            self.connect()
                .with_migration_lock_wait_timeout(lock_wait)
                .with_migration_statement_timeout(statement),
        )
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
            "CREATE TABLE marker(id INTEGER); SELECT U&\"pg\\005Fadvisory_unlock_all\"();",
        ]
    }

    fn outside_transaction_script(&self) -> &'static str {
        "CREATE INDEX CONCURRENTLY notes_title ON notes (title); CREATE INDEX CONCURRENTLY notes_id ON notes (id);"
    }
}

/// Prints every other session of the target and the locks they hold or
/// await, on a fresh connection.
fn report_sessions(url: &str) {
    let mut client = match postgres::Client::connect(url, postgres::NoTls) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("  cannot connect to report sessions: {error}");

            return;
        }
    };

    for sql in [bounds::POSTGRES_SESSIONS, bounds::POSTGRES_LOCKS] {
        match client.query(sql, &[]) {
            Ok(rows) => rows
                .iter()
                .for_each(|row| eprintln!("  {}", row.get::<_, String>(0))),
            Err(error) => eprintln!("  cannot report: {error}"),
        }
    }
}

/// Runs `cases` against a fresh Postgres container, under a [`Watchdog`]
/// named `suite`.
fn with_postgres(suite: &'static str, cases: impl FnOnce(Pg)) {
    let node = Postgres::default()
        .with_tag(rupa_conformance::images::postgres())
        .start()
        .expect("start postgres container");
    let pg = Pg {
        url: bounds::postgres_url(
            node.get_host().expect("container host"),
            node.get_host_port_ipv4(5432).expect("container port"),
        ),
    };
    let url = pg.url.clone();
    let _watchdog = Watchdog::arm(suite, move || report_sessions(&url));

    cases(pg);
}

#[test]
fn sync_migrations() {
    with_postgres("postgres sync migrations", |mut pg| {
        sync::run(&mut pg);
        postgres_cases::run(&mut pg);
    });
}

#[test]
fn async_migrations() {
    with_postgres("postgres async migrations", |pg| {
        asynchronous::run(&mut Blocked(pg));
    });
}
