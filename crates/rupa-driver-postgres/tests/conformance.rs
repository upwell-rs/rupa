//! Runs the shared conformance suite against a real Postgres in Docker.

mod common;

use std::time::Duration;

use common::Server;
use rupa::sync::{Connect as _, TxConnection};
use rupa::{DbConfig, DialectId, DriverConfig, PostgresOptions, Registry};
use rupa_conformance::{Blocking, Harness, POSTGRES_DDL};
use rupa_driver_postgres::{PgDriver, PgExecutor, PgPool};

struct Pg(Blocking<PgExecutor>);

impl Harness for Pg {
    type Exec = Blocking<PgExecutor>;

    async fn reset(&mut self) {
        self.0.0.clean().expect("clean");
        self.0
            .0
            .client()
            .batch_execute(POSTGRES_DDL)
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut Blocking<PgExecutor> {
        &mut self.0
    }
}

#[test]
fn conformance() {
    let server = Server::start();
    let url = server.url.as_str();
    let client = server.client();
    let mut h = Pg(Blocking(PgExecutor::new(client)));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));

    let other = Blocking(PgExecutor::new(server.client()));
    pollster::block_on(rupa_conformance::run_locks(&h.0, &other));
    pollster::block_on(h.reset());
    pollster::block_on(rupa_conformance::loads_read_one_snapshot(&h.0, &other));
    rupa_conformance::lock_waits_sync(&h.0.0, &other.0);
    pollster::block_on(h.reset());
    rupa_conformance::concurrent_read_then_write_sync(&h.0.0, &other.0);

    h.0.0
        .client()
        .batch_execute(POSTGRES_DDL)
        .expect("reset schema");
    let writers: Vec<_> = (0..4).map(|_| PgExecutor::new(server.client())).collect();
    rupa_conformance::run_concurrent_upserts(&writers, 50, |_| false);

    observed(&server, &mut h);

    // Again through the registry: an r2d2 pool behind a type-erased `Database`.
    let config = DbConfig::new(url)
        .driver(DriverConfig::PostgresSync(PostgresOptions::default()))
        .max_connections(3);
    let db = pollster::block_on(Registry::new().with(PgDriver).connect(&config)).expect("pool");
    pollster::block_on(rupa_conformance::run_database(&db, POSTGRES_DDL));
}

/// What the executor and its pool report, also of connecting, and of
/// migrations run on a database of their own.
fn observed(server: &Server, h: &mut Pg) {
    pollster::block_on(h.reset());
    let slow = PgExecutor::new(server.client()).with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed_sync(&h.0.0, &slow);

    h.0.0
        .client()
        .batch_execute("CREATE DATABASE observed_migration")
        .expect("create a database");
    let (server_url, _) = server.url.rsplit_once('/').expect("a database name");
    let url = format!("{server_url}/observed_migration");
    rupa_conformance::run_observed_migration_sync(|| {
        PgExecutor::new(postgres::Client::connect(&url, postgres::NoTls).expect("connect"))
    });
    rupa_conformance::run_observed_connection_sync(DialectId::Postgres, &server.url, |url| {
        PgPool::connect_one(&DbConfig::new(url))
    });
    rupa_conformance::run_observed_checkout_sync(
        &PgPool::connect(&rupa_conformance::impatient_pool_of_one(&server.url)).expect("pool"),
    );
}
