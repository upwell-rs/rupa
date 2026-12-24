//! Helpers the integration tests share: the database containers.

use std::time::Duration;

use rupa::asynchronous::{Connect as _, Executor};
use rupa::migrate::asynchronous::Session;
use rupa::{DbConfig, Dialect as _, DialectId, PoolConfig, TxError};
use rupa_driver_sqlx::mysql::MySqlExecutor;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::{PoolBackend, SqlxExecutor, SqlxPool};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::core::Mount;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};

/// A running Postgres container, stopped when it is dropped.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
pub struct PgServer {
    pub url: String,
    _node: ContainerAsync<Postgres>,
}

#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
impl PgServer {
    /// Starts the Postgres image this run tests.
    pub async fn start() -> Self {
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

        Self { url, _node: node }
    }

    /// A new executor on the server.
    pub async fn connect(&self) -> PgExecutor {
        PgExecutor::connect(&self.url).await.expect("connect")
    }
}

/// A running MySQL container, stopped when it is dropped.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
pub struct MySqlServer {
    pub url: String,
    _node: ContainerAsync<Mysql>,
}

#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
impl MySqlServer {
    /// Starts the MySQL image this run tests.
    pub async fn start() -> Self {
        let node = Mysql::default()
            .with_tag(rupa_conformance::images::mysql())
            .with_cmd(rupa_conformance::images::MYSQL_ARGS)
            .with_mount(Mount::tmpfs_mount(rupa_conformance::images::MYSQL_DATA_DIR))
            .start()
            .await
            .expect("start mysql container");
        let url = format!(
            "mysql://root@127.0.0.1:{}/test",
            node.get_host_port_ipv4(3306).await.expect("port")
        );

        Self { url, _node: node }
    }

    /// A new executor on the server. MySQL restarts once during
    /// initialization, so this retries until it accepts.
    pub async fn connect(&self) -> MySqlExecutor {
        for _ in 0..60 {
            match MySqlExecutor::connect(&self.url).await {
                Ok(exec) => return exec,
                Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }

        panic!("connect");
    }
}

/// A pool that gives up on a checkout at once.
fn impatient() -> PoolConfig {
    PoolConfig::default().acquire_timeout(Some(Duration::from_millis(100)))
}

/// What connecting to `url` reports, of a single connection and of a pool's,
/// and what a pool there reports when it has no free connection.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
pub async fn observed_connections<DB: PoolBackend>(dialect: DialectId, url: &str) {
    rupa_conformance::run_observed_connection(dialect, url, async |url| {
        SqlxExecutor::<DB>::connect(&url).await
    })
    .await;
    rupa_conformance::run_observed_connection(dialect, url, async |url| {
        SqlxPool::<DB>::connect_one(&DbConfig::new(url)).await
    })
    .await;
    rupa_conformance::run_observed_checkout(
        &SqlxPool::<DB>::connect(&rupa_conformance::impatient_pool_of_one(url))
            .await
            .expect("pool"),
    )
    .await;
}

/// What `exec` reports, over an empty conformance schema, of connecting and of
/// migrations run on a database of their own on the server at `url`. `slow` is
/// another executor there, for which every statement is a slow one.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
pub async fn observed<DB: PoolBackend>(exec: &SqlxExecutor<DB>, slow: &SqlxExecutor<DB>, url: &str)
where
    SqlxExecutor<DB>: Session,
    <SqlxExecutor<DB> as Executor>::Error: From<TxError>,
{
    rupa_conformance::run_observed(exec, slow).await;
    rupa_conformance::run_observed_script(exec, async |sql: &str| exec.script(sql).await).await;

    exec.script("CREATE DATABASE observed_migration")
        .await
        .expect("create a database");
    let (server_url, _) = url.rsplit_once('/').expect("a database name");
    let migrated = format!("{server_url}/observed_migration");
    let connect = async || {
        SqlxExecutor::<DB>::connect(&migrated)
            .await
            .expect("connect")
    };

    rupa_conformance::run_observed_migration(connect).await;
    rupa_conformance::run_observed_cancelled_migration(connect().await).await;
    observed_connections::<DB>(exec.dialect().id(), url).await;
    rupa_conformance::run_observed_connection_timeout(exec.dialect().id(), async |url| {
        SqlxPool::<DB>::connect(&DbConfig::new(url).pool(impatient())).await
    })
    .await;
}
