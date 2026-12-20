//! Statements holding run-time text (`raw().ident(..)`, `raw().sql_unchecked(..)`)
//! are prepared for one run on every sqlx backend: sqlx's statement cache
//! does not grow, whether the rows are collected, streamed or not read at
//! all. The same statement written with static text is kept, which shows
//! the count would move.

mod common;

use common::{MySqlServer, PgServer};
use futures_util::StreamExt as _;
use rupa::core::builder::RawBuilder;
use rupa::{Execute as _, raw};
use rupa_driver_sqlx::sqlite::SqliteExecutor;
use rupa_driver_sqlx::{Backend, SqlxExecutor};

/// The statement `build` makes of each of `texts`, run as an affected count,
/// collected and streamed: the count, the collected rows and the streamed
/// rows.
async fn three_ways<DB: Backend>(
    exec: &SqlxExecutor<DB>,
    build: impl Fn(&'static str) -> RawBuilder,
    texts: [&'static str; 3],
) -> (u64, Vec<i64>, Vec<i64>) {
    let [first, second, third] = texts;
    let affected = build(first)
        .affected()
        .execute(exec)
        .await
        .expect("affected");
    let collected = build(second)
        .rows::<Vec<i64>>()
        .execute(exec)
        .await
        .expect("collected");
    let mut streamed = Vec::new();
    let mut rows = build(third).rows::<Vec<i64>>().streamed().execute(exec);

    while let Some(row) = rows.next().await {
        streamed.push(row.expect("streamed row"));
    }

    drop(rows);

    (affected, collected, streamed)
}

async fn run_time_text_is_not_kept<DB: Backend>(mut exec: SqlxExecutor<DB>) {
    let before = exec.cached_statements();

    let (_, collected, streamed) = three_ways(
        &exec,
        |number| raw().sql("SELECT ").sql_unchecked(number),
        ["1", "2", "3"],
    )
    .await;

    assert_eq!(collected, vec![2]);
    assert_eq!(streamed, vec![3]);
    assert_eq!(exec.cached_statements(), before, "run-time text is kept");

    let (_, collected, streamed) = three_ways(
        &exec,
        |text| raw().sql(text),
        ["SELECT 4", "SELECT 5", "SELECT 6"],
    )
    .await;

    assert_eq!(collected, vec![5]);
    assert_eq!(streamed, vec![6]);
    assert_eq!(
        exec.cached_statements(),
        before + 3,
        "static text is kept as before"
    );
}

#[tokio::test]
async fn sqlite_run_time_text_is_not_kept() {
    let exec = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect");

    run_time_text_is_not_kept(exec).await;
}

#[tokio::test]
async fn postgres_run_time_text_is_not_kept() {
    let server = PgServer::start().await;

    run_time_text_is_not_kept(server.connect().await).await;
}

#[tokio::test]
async fn mysql_run_time_text_is_not_kept() {
    let server = MySqlServer::start().await;

    run_time_text_is_not_kept(server.connect().await).await;
}
