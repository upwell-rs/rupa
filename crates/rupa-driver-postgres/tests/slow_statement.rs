//! The slow-statement threshold reaches every connection, however it is
//! opened: each reports the statement it runs as slow, and one without a
//! threshold does not.

mod common;

use std::time::Duration;

use common::Server;
use rupa::sync::{Connect, Pool};
use rupa::{DbConfig, PoolConfig};
use rupa_conformance::POSTGRES_DDL;
use rupa_driver_postgres::{PgExecutor, PgManager, PgPool};

/// A threshold every statement reaches.
const REACHED: Duration = Duration::from_nanos(1);

/// Runs the shared observation cases, which check that `conn` reports a
/// statement as slow and that a connection without a threshold reports none.
fn assert_reports_slow(server: &Server, conn: &PgExecutor) {
    let mut client = server.client();

    client.batch_execute(POSTGRES_DDL).expect("reset schema");
    rupa_conformance::run_observed_sync(&PgExecutor::new(client), conn);
}

#[test]
fn threshold_reaches_every_connection() {
    let server = Server::start();
    let manager = || PgManager::new(server.url.parse().expect("url"));
    let mut config = DbConfig::new(server.url.as_str()).max_connections(1);

    config.pool.slow_statement = Some(REACHED);

    let wrapped = PgExecutor::new(server.client()).with_slow_statement(REACHED);
    let single = PgPool::connect_one(&config).expect("connect");
    let pools = [
        PgPool::connect(&config).expect("pool"),
        PgPool::new(
            manager(),
            &PoolConfig::default().slow_statement(Some(REACHED)),
        )
        .expect("pool"),
        PgPool::new(
            manager().slow_statement(Some(REACHED)),
            &PoolConfig::default(),
        )
        .expect("pool"),
    ];

    assert_reports_slow(&server, &wrapped);
    assert_reports_slow(&server, &single);

    for pool in &pools {
        assert_reports_slow(&server, &pool.get().expect("checkout"));
    }
}
