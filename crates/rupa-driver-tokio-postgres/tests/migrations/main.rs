//! Runs the shared migration cases through native async tokio-postgres
//! sessions, plus async-only cancellation behaviour, against a real Postgres
//! in Docker: one container, reset between cases. Every statement and the
//! suite as a whole are bounded ([`bounds`]), so a session that keeps a lock
//! fails the waiting case instead of hanging the binary.

mod cancellation;
mod lock_loss;

use std::future::Future;
use std::time::Duration;

use rupa_conformance::migrations::asynchronous::{self, Harness, Target};
use rupa_conformance::migrations::bounds::{self, Watchdog};
use rupa_driver_tokio_postgres::PgExecutor;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use tokio::runtime::Runtime;

/// The `public` schema of a disposable Postgres database, with the runtime
/// that drives its connections.
struct Pg {
    url: String,
    runtime: Runtime,
}

impl Pg {
    async fn client(url: &str) -> tokio_postgres::Client {
        let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .expect("connect");

        tokio::spawn(connection);

        client
    }

    fn inspect<T>(&self, query: impl AsyncFnOnce(tokio_postgres::Client) -> T) -> T {
        self.runtime
            .block_on(async { query(Self::client(&self.url).await).await })
    }
}

impl Harness for Pg {
    type Session = PgExecutor;

    fn connect(&self) -> PgExecutor {
        self.runtime.block_on(async {
            PgExecutor::new(Self::client(&self.url).await)
                .with_migration_lock_timeout(Duration::from_millis(250))
        })
    }

    fn bounded(&self, lock_wait: Duration, statement: Duration) -> Option<PgExecutor> {
        Some(
            self.connect()
                .with_migration_lock_wait_timeout(lock_wait)
                .with_migration_statement_timeout(statement),
        )
    }

    fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }
}

impl Target for Pg {
    fn reset(&mut self) {
        self.execute("DROP SCHEMA IF EXISTS public CASCADE; CREATE SCHEMA public;");
    }

    fn execute(&self, sql: &str) {
        self.inspect(async |client| client.batch_execute(sql).await.expect("setup SQL"));
    }

    fn count(&self, sql: &str) -> i64 {
        self.inspect(async |client| {
            client
                .query_one(sql, &[])
                .await
                .expect("inspection count")
                .get(0)
        })
    }

    fn table_exists(&self, name: &str) -> bool {
        self.inspect(async |client| {
            client
                .query_one(
                    "SELECT to_regclass('public.' || quote_ident($1)) IS NOT NULL",
                    &[&name],
                )
                .await
                .expect("schema inspection")
                .get(0)
        })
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
/// await, on a fresh connection driven by a runtime of its own, since the
/// suite's runtime may be the one that is stuck.
fn report_sessions(url: &str) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("  cannot start a runtime to report sessions: {error}");

            return;
        }
    };

    runtime.block_on(async {
        let client = match tokio_postgres::connect(url, tokio_postgres::NoTls).await {
            Ok((client, connection)) => {
                tokio::spawn(connection);

                client
            }
            Err(error) => {
                eprintln!("  cannot connect to report sessions: {error}");

                return;
            }
        };

        for sql in [bounds::POSTGRES_SESSIONS, bounds::POSTGRES_LOCKS] {
            match client.query(sql, &[]).await {
                Ok(rows) => rows
                    .iter()
                    .for_each(|row| eprintln!("  {}", row.get::<_, String>(0))),
                Err(error) => eprintln!("  cannot report: {error}"),
            }
        }
    });
}

#[test]
fn migrations() {
    let runtime = Runtime::new().expect("tokio runtime");
    let (node, url) = runtime.block_on(async {
        let node = Postgres::default()
            .with_tag(rupa_conformance::images::postgres())
            .start()
            .await
            .expect("start postgres container");
        let url = bounds::postgres_url(
            node.get_host().await.expect("container host"),
            node.get_host_port_ipv4(5432).await.expect("container port"),
        );

        (node, url)
    });
    let watched = url.clone();
    let _watchdog = Watchdog::arm("postgres async migrations", move || {
        report_sessions(&watched)
    });
    let mut pg = Pg { url, runtime };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        asynchronous::run(&mut pg);
        cancellation::run(&mut pg);
        lock_loss::run(&mut pg);
    }));

    pg.runtime.block_on(async move { drop(node) });

    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
