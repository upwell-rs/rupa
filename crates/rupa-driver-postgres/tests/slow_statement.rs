//! The slow-statement threshold reaches every connection, however it is
//! opened. What is reported is the conformance suite's to check.

mod common;

use std::time::Duration;

use common::Server;
use rupa::sync::{Connect, Pool};
use rupa::{DbConfig, PoolConfig};
use rupa_driver_postgres::{PgExecutor, PgManager, PgPool};

const UNSET: &str = "slow_statement: Slow(None)";
const SET: &str = "slow_statement: Slow(Some(250ms))";

fn assert_shows(conn: &PgExecutor, expected: &str) {
    let shown = format!("{conn:?}");

    assert!(shown.contains(expected), "{shown}");
}

#[test]
fn threshold_reaches_every_connection() {
    let server = Server::start();
    let threshold = Duration::from_millis(250);
    let mut config = DbConfig::new(server.url.as_str()).max_connections(1);

    assert_shows(&PgExecutor::new(server.client()), UNSET);
    assert_shows(
        &PgExecutor::new(server.client()).with_slow_statement(threshold),
        SET,
    );

    config.pool.slow_statement = Some(threshold);

    let pool = PgPool::connect(&config).expect("pool");

    assert_shows(&pool.get().expect("checkout"), SET);
    assert_shows(&PgPool::connect_one(&config).expect("connect"), SET);

    let manager = PgManager::new(server.url.parse().expect("url"));
    let pool = PgPool::new(
        manager,
        &PoolConfig::default().slow_statement(Some(threshold)),
    )
    .expect("pool");

    assert_shows(&pool.get().expect("checkout"), SET);

    let manager = PgManager::new(server.url.parse().expect("url")).slow_statement(Some(threshold));
    let pool = PgPool::new(manager, &PoolConfig::default()).expect("pool");

    assert_shows(&pool.get().expect("checkout"), SET);
}
