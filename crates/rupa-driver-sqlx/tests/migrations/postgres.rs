use std::time::Duration;

use rupa::core::asynchronous::Connect;
use rupa::core::config::DbConfig;
use rupa::drivers::postgres::PgPool;
use rupa::migrate::Policy;
use rupa_conformance::migrations::asynchronous;
use rupa_conformance::migrations::bounds::{self, Watchdog};
use rupa_driver_sqlx::SqlxExecutor;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use tokio::runtime::Runtime;

use super::{Spec, Sqlx, cancellation, interop, keep, lock_loss};

const SPEC: Spec = Spec {
    reset: "DROP SCHEMA IF EXISTS public CASCADE; CREATE SCHEMA public;",
    table_exists: "SELECT CASE WHEN to_regclass('public.' || quote_ident($1)) IS NULL THEN 0 ELSE 1 END::int8",
    forbidden: &[
        "CREATE TABLE marker(id INTEGER); SET search_path = pg_catalog;",
        "CREATE TABLE marker(id INTEGER); RESET ALL;",
        "CREATE TABLE marker(id INTEGER); DISCARD ALL;",
        "CREATE TABLE marker(id INTEGER); SELECT pg_advisory_unlock_all();",
        "CREATE TABLE marker(id INTEGER); COPY marker FROM STDIN;",
        "CREATE TABLE marker(id INTEGER); PREPARE TRANSACTION 'escape';",
        "CREATE TABLE marker(id INTEGER); SELECT U&\"pg\\005Fadvisory_unlock_all\"();",
    ],
    outside: "CREATE INDEX CONCURRENTLY notes_title ON notes (title); CREATE INDEX CONCURRENTLY notes_id ON notes (id);",
};

/// Prints every other session of the target and the locks they hold or
/// await, on a fresh native connection.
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

/// The shared async cases on sqlx, then interop with the native driver.
/// Every statement and the suite as a whole are bounded ([`bounds`]).
#[test]
fn postgres() {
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
    let _watchdog = Watchdog::arm("sqlx postgres migrations", move || {
        report_sessions(&watched)
    });
    let mut target = Sqlx::<sqlx::Postgres> {
        url,
        runtime,
        spec: SPEC,
        reconnect: keep,
        bound,
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        asynchronous::run(&mut target);

        eprintln!("migration interop postgres");
        rupa_conformance::migrations::Target::reset(&mut target);
        interop::run(
            || {
                let client =
                    postgres::Client::connect(&target.url, postgres::NoTls).expect("connect");

                rupa_driver_postgres::PgExecutor::new(client)
                    .with_migration_lock_timeout(Duration::from_millis(250))
            },
            || {
                target
                    .runtime
                    .block_on(SqlxExecutor::<sqlx::Postgres>::connect(&target.url))
                    .expect("connect")
                    .with_migration_lock_timeout(Duration::from_millis(250))
            },
            &target.runtime,
            Policy::TransactionalRequired,
        );

        eprintln!("migration interop postgres tokio-postgres");
        rupa_conformance::migrations::Target::reset(&mut target);
        interop::run_async(
            || {
                target
                    .runtime
                    .block_on(PgPool::connect_one(&DbConfig::new(&target.url)))
                    .expect("connect")
                    .with_migration_lock_timeout(Duration::from_millis(250))
            },
            || {
                target
                    .runtime
                    .block_on(SqlxExecutor::<sqlx::Postgres>::connect(&target.url))
                    .expect("connect")
                    .with_migration_lock_timeout(Duration::from_millis(250))
            },
            &target.runtime,
            Policy::TransactionalRequired,
        );

        cancellation::run(
            &mut target,
            "CREATE TABLE lost (id INTEGER); SELECT pg_sleep(1);",
        );

        lock_loss::run(
            &mut target,
            "CREATE TABLE marker (id INTEGER); DO $$ BEGIN PERFORM pg_advisory_unlock_all(); END $$;",
            Policy::TransactionalRequired,
            false,
        );
    }));

    target.runtime.block_on(async move { drop(node) });

    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// A connection whose runs wait at most `lock_wait` and let each statement
/// run at most `statement`.
fn bound(
    executor: SqlxExecutor<sqlx::Postgres>,
    lock_wait: Duration,
    statement: Duration,
) -> SqlxExecutor<sqlx::Postgres> {
    executor
        .with_migration_lock_wait_timeout(lock_wait)
        .with_migration_statement_timeout(statement)
}
