//! The slow-statement threshold on a real MySQL 8 (Docker): where it comes
//! from on a connection opened by a pool and on one opened without.

mod common;

use std::time::Duration;

use common::Server;
use rupa::DbConfig;
use rupa::core::config::PoolConfig;
use rupa::core::observe::Slow;
use rupa::sync::{Connect, Pool};
use rupa_driver_mysql::{MySqlExecutor, MySqlManager, MySqlPool};

const THRESHOLD: Duration = Duration::from_millis(200);

fn a_connection_opened_without_a_pool_takes_it_from_the_setter(exec: MySqlExecutor) {
    assert_eq!(exec.slow_statement(), Slow::default());

    let exec = exec.with_slow_statement(THRESHOLD);

    assert_eq!(exec.slow_statement(), Slow::from(Some(THRESHOLD)));
}

fn a_pool_passes_its_configured_threshold_on(server: &Server) {
    let url = server.url.as_str();
    let pool_config = PoolConfig::default().slow_statement(Some(THRESHOLD));
    let mut config = DbConfig::new(url);

    config.pool = pool_config;

    let connected = MySqlPool::connect(&config).expect("pool");
    let built = MySqlPool::new(MySqlManager::new(server.opts.clone()), &pool_config).expect("pool");
    let single = <MySqlPool as Connect>::connect_one(&config).expect("connect");

    for pool in [connected, built] {
        let conn = pool.get().expect("checkout");

        assert_eq!(conn.slow_statement(), Slow::from(Some(THRESHOLD)));
    }

    assert_eq!(single.slow_statement(), Slow::from(Some(THRESHOLD)));
}

fn a_hand_built_managers_threshold_holds_unless_the_config_sets_one(server: &Server) {
    let manager = MySqlManager::new(server.opts.clone()).slow_statement(Some(THRESHOLD));
    let other = THRESHOLD * 2;
    let kept = MySqlPool::new(manager.clone(), &PoolConfig::default()).expect("pool");
    let overwritten =
        MySqlPool::new(manager, &PoolConfig::default().slow_statement(Some(other))).expect("pool");

    assert_eq!(
        kept.get().expect("checkout").slow_statement(),
        Slow::from(Some(THRESHOLD))
    );
    assert_eq!(
        overwritten.get().expect("checkout").slow_statement(),
        Slow::from(Some(other))
    );
}

#[test]
fn slow_statement_threshold() {
    let server = Server::start();

    a_connection_opened_without_a_pool_takes_it_from_the_setter(server.connect());
    a_pool_passes_its_configured_threshold_on(&server);
    a_hand_built_managers_threshold_holds_unless_the_config_sets_one(&server);
}
