//! Statements holding a name or text made at run time are prepared and
//! dropped, never kept in the statement cache, buffered and streamed.

use futures_util::TryStreamExt;
use rupa::core::builder::RawBuilder;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa_driver_tokio_postgres::PgExecutor;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;

/// The one `int8` column of a row.
#[derive(Debug, PartialEq)]
struct Count(i64);

impl FromRow for Count {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(n) => Ok(Count(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

fn counted(limit: usize) -> RawBuilder {
    raw()
        .sql("SELECT count(*)::int8 FROM ")
        .ident("pg_class")
        .sql_unchecked(format!(" LIMIT {limit}"))
}

#[tokio::test]
async fn run_time_statements_are_not_kept() {
    let node = Postgres::default()
        .start()
        .await
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().await.expect("host"),
        node.get_host_port_ipv4(5432).await.expect("port")
    );
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("connect");

    tokio::spawn(connection);

    let exec = PgExecutor::new(client);

    raw()
        .sql("SELECT 1::int8")
        .rows::<Vec<Count>>()
        .execute(&exec)
        .await
        .expect("static");

    assert_eq!(exec.statement_cache().len(), 1, "static SQL is kept");

    for limit in 1..=5 {
        let rows = counted(limit)
            .rows::<Vec<Count>>()
            .execute(&exec)
            .await
            .expect("buffered");

        assert_eq!(rows.len(), 1);

        let streamed: Vec<Count> = counted(limit)
            .rows::<Vec<Count>>()
            .streamed()
            .execute(&exec)
            .try_collect()
            .await
            .expect("streamed");

        assert_eq!(streamed.len(), 1);
    }

    assert_eq!(
        exec.statement_cache().len(),
        1,
        "run-time statements left the cache as it was"
    );
}
