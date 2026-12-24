//! Helpers the integration tests share: the database containers.

use std::time::Duration;

use rupa::migrate::asynchronous::Session;
use rupa_driver_sqlx::mysql::MySqlExecutor;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::{Backend, SqlxExecutor};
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

/// What `exec` reports, over an empty conformance schema, and nothing of a
/// migration run on a database of its own on the server at `url`. `slow` is
/// another executor there, for which every statement is a slow one.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
pub async fn observed<DB: Backend>(exec: &SqlxExecutor<DB>, slow: &SqlxExecutor<DB>, url: &str)
where
    SqlxExecutor<DB>: Session,
{
    rupa_conformance::run_observed(exec, slow).await;

    exec.script("CREATE DATABASE observed_migration")
        .await
        .expect("create a database");
    let (server_url, _) = url.rsplit_once('/').expect("a database name");
    let mut session = SqlxExecutor::<DB>::connect(&format!("{server_url}/observed_migration"))
        .await
        .expect("connect");
    rupa_conformance::run_observed_migration(&mut session).await;
}
