//! Helpers the integration tests share.

use rupa::FromRow;
use rupa::core::{ResultError, Row, SqlType, Value};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};

/// The one `int8` column of a row.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
#[derive(Debug, PartialEq)]
pub struct Count(pub i64);

impl FromRow for Count {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(n) => Ok(Count(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

/// A running Postgres container, stopped when it is dropped.
pub struct Server {
    pub url: String,
    _node: ContainerAsync<Postgres>,
}

impl Server {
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

    /// A new session on the server, its connection driven by a spawned task.
    pub async fn client(&self) -> tokio_postgres::Client {
        let (client, connection) = tokio_postgres::connect(&self.url, tokio_postgres::NoTls)
            .await
            .expect("connect");

        tokio::spawn(connection);

        client
    }
}
