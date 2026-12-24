//! The slow-statement threshold reaching the connections.

use std::time::Duration;

use rupa_core::asynchronous::{Connect, Pool};
use rupa_core::config::{DbConfig, PoolConfig};
use rupa_core::observe::Slow;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::AsyncRunner;

use super::{PgManager, PgPool};

#[tokio::test]
async fn the_slow_statement_threshold_reaches_every_connection() {
    let node = Postgres::default()
        .with_tag(rupa_conformance::images::postgres())
        .start()
        .await
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().await.expect("host"),
        node.get_host_port_ipv4(5432).await.expect("port")
    );
    let threshold = Duration::from_millis(200);
    let pooled = PoolConfig::default().slow_statement(Some(threshold));
    let config = DbConfig::new(url.as_str()).pool(pooled);

    let pool = PgPool::connect(&config).await.expect("pool");
    let plain = PgPool::connect(&DbConfig::new(url.as_str()))
        .await
        .expect("pool without a threshold");
    let alone = <PgPool as Connect>::connect_one(&config)
        .await
        .expect("connection");
    let set = <PgPool as Connect>::connect_one(&DbConfig::new(url.as_str()))
        .await
        .expect("connection")
        .with_slow_statement(threshold);

    let manager =
        PgManager::new(url.parse().expect("url")).slow_statement(Some(Duration::from_secs(1)));
    let built = PgPool::new(manager.clone(), &PoolConfig::default())
        .await
        .expect("pool of a hand-built manager");
    let overridden = PgPool::new(manager, &pooled)
        .await
        .expect("pool of a hand-built manager and a threshold");

    let expected = Slow::from(Some(threshold));
    let own = Slow::from(Some(Duration::from_secs(1)));

    assert_eq!(pool.get().await.expect("checkout").slow, expected);
    assert_eq!(plain.get().await.expect("checkout").slow, Slow::default());
    assert_eq!(alone.slow, expected);
    assert_eq!(set.slow, expected);
    assert_eq!(built.get().await.expect("checkout").slow, own);
    assert_eq!(overridden.get().await.expect("checkout").slow, expected);
}
