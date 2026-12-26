//! The slow-statement threshold reaching the connections that report with it.

use std::time::Duration;

use rupa_core::asynchronous::{Connect, Pool};
use rupa_core::config::{DbConfig, PoolConfig};
use rupa_core::observe::Slow;

use crate::sqlite::{SqliteExecutor, SqliteManager, SqlitePool};

const THRESHOLD: Duration = Duration::from_millis(250);

fn config() -> DbConfig {
    let mut config = DbConfig::new("sqlite::memory:");

    config.pool = PoolConfig::default().slow_statement(Some(THRESHOLD));

    config
}

#[tokio::test]
async fn a_pool_passes_its_threshold_to_its_connections() {
    let pool = SqlitePool::connect(&config()).await.expect("pool");

    let connection = pool.get().await.expect("connection");

    assert_eq!(connection.slow, Slow::from(Some(THRESHOLD)));
}

#[tokio::test]
async fn a_managers_threshold_holds_unless_the_pool_config_sets_one() {
    let own = Duration::from_secs(2);
    let manager = SqliteManager::from_config(&DbConfig::new("sqlite::memory:"))
        .expect("manager")
        .slow_statement(Some(own));
    let kept = SqlitePool::new(manager.clone(), &PoolConfig::default())
        .await
        .expect("pool");
    let replaced = SqlitePool::new(manager, &config().pool)
        .await
        .expect("pool");

    let kept = kept.get().await.expect("connection");
    let replaced = replaced.get().await.expect("connection");

    assert_eq!(kept.slow, Slow::from(Some(own)));
    assert_eq!(replaced.slow, Slow::from(Some(THRESHOLD)));
}

#[tokio::test]
async fn one_connection_gets_the_configured_threshold() {
    let connection = <SqlitePool as Connect>::connect_one(&config())
        .await
        .expect("connection");

    assert_eq!(connection.slow, Slow::from(Some(THRESHOLD)));
}

#[tokio::test]
async fn an_executor_takes_a_threshold_of_its_own() {
    let plain = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connection");

    assert_eq!(plain.slow, Slow::default(), "nothing is slow by default");

    let connection = plain.with_slow_statement(THRESHOLD);

    assert_eq!(connection.slow, Slow::from(Some(THRESHOLD)));
}
