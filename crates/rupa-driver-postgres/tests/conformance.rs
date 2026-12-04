//! Runs the shared conformance suite against a real Postgres in Docker.

use rupa::sync::TxConnection;
use rupa::{DbConfig, DriverConfig, PostgresOptions, Registry};
use rupa_conformance::{Blocking, Harness, POSTGRES_DDL};
use rupa_driver_postgres::{PgDriver, PgExecutor};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::SyncRunner;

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
    let node = Postgres::default()
        .with_tag(rupa_conformance::images::postgres())
        .start()
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().unwrap(),
        node.get_host_port_ipv4(5432).unwrap()
    );
    let client = postgres::Client::connect(&url, postgres::NoTls).expect("connect");
    let mut h = Pg(Blocking(PgExecutor::new(client)));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));

    let other = postgres::Client::connect(&url, postgres::NoTls).expect("connect");
    let other = Blocking(PgExecutor::new(other));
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
    let writers: Vec<_> = (0..4)
        .map(|_| {
            PgExecutor::new(postgres::Client::connect(&url, postgres::NoTls).expect("connect"))
        })
        .collect();
    rupa_conformance::run_concurrent_upserts(&writers, 50, |_| false);

    // Again through the registry: an r2d2 pool behind a type-erased `Database`.
    let config = DbConfig::new(&url)
        .driver(DriverConfig::PostgresSync(PostgresOptions::default()))
        .max_connections(3);
    let db = pollster::block_on(Registry::new().with(PgDriver).connect(&config)).expect("pool");
    pollster::block_on(rupa_conformance::run_database(&db, POSTGRES_DDL));
}
