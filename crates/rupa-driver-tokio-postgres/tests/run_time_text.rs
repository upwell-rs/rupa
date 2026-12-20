//! Statements holding a name or text made at run time are prepared and
//! dropped, never kept in the statement cache, buffered and streamed.

mod common;

use common::{Count, Server};
use futures_util::TryStreamExt;
use rupa::core::builder::RawBuilder;
use rupa::{Execute as _, raw};
use rupa_driver_tokio_postgres::PgExecutor;

fn counted(limit: usize) -> RawBuilder {
    raw()
        .sql("SELECT count(*)::int8 FROM ")
        .ident("pg_class")
        .sql_unchecked(format!(" LIMIT {limit}"))
}

#[tokio::test]
async fn run_time_statements_are_not_kept() {
    let server = Server::start().await;
    let exec = PgExecutor::new(server.client().await);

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
