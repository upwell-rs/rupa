//! Tests of the pool and its URLs.

use super::*;
use rupa_core::sync::Pool;
use std::path::PathBuf;

#[test]
fn urls() {
    assert_eq!(
        SqliteTarget::parse("sqlite::memory:"),
        Ok(SqliteTarget::Memory)
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://:memory:"),
        Ok(SqliteTarget::Memory)
    );
    let file = |p: &str, mode| SqliteTarget::File {
        path: PathBuf::from(p),
        mode,
    };
    assert_eq!(
        SqliteTarget::parse("sqlite://data/app.db"),
        Ok(file("data/app.db", OpenMode::ReadWriteCreate))
    );
    assert_eq!(
        SqliteTarget::parse("SQLITE:app.db?mode=ro"),
        Ok(file("app.db", OpenMode::ReadOnly))
    );
    assert_eq!(
        SqliteTarget::parse("sqlite:///var/app.db?mode=rw"),
        Ok(file("/var/app.db", OpenMode::ReadWrite))
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://"),
        Err(SqliteUrlError::MissingPath)
    );
    assert_eq!(
        SqliteTarget::parse("sqlite://x.db?cache=shared"),
        Err(SqliteUrlError::UnsupportedParameter {
            parameter: "cache=shared".into()
        })
    );
    assert_eq!(
        SqliteTarget::parse("postgres://app:hunter2@db/app"),
        Err(SqliteUrlError::NotSqlite {
            url: "postgres://app:***@db/app".into()
        }),
        "the URL is kept without its password"
    );
}

#[test]
fn the_slow_statement_threshold_reaches_connections() {
    let threshold = Some(Duration::from_millis(200));
    let mut config = DbConfig::new("sqlite::memory:");

    config.pool = PoolConfig::default().slow_statement(threshold);

    let pool = SqlitePool::connect(&config).expect("a pool");
    let pooled = pool.get().expect("a connection");
    let single = <SqlitePool as Connect>::connect_one(&config).expect("a connection");

    assert_eq!(pooled.slow, Slow::from(threshold));
    assert_eq!(single.slow, Slow::from(threshold));
}

#[test]
fn a_pool_config_overwrites_the_managers_threshold_only_when_set() {
    let own = Some(Duration::from_millis(100));
    let configured = Some(Duration::from_millis(200));
    let slow_of = |config: PoolConfig| {
        let manager = SqliteManager::new(SqliteTarget::Memory).slow_statement(own);
        let pool = SqlitePool::new(manager, &config).expect("a pool");

        pool.get().expect("a connection").slow
    };

    let kept = slow_of(PoolConfig::default());
    let overwritten = slow_of(PoolConfig::default().slow_statement(configured));

    assert_eq!(kept, Slow::from(own));
    assert_eq!(overwritten, Slow::from(configured));
}
