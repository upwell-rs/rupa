//! Statements holding run-time text (`raw().ident(..)`, `raw().sql_unchecked(..)`)
//! are prepared for one run on every sqlx backend: sqlx's statement cache
//! does not grow, whether the rows are collected, streamed or not read at
//! all. The same statement written with static text is kept, which shows
//! the count would move.

use futures_util::StreamExt as _;
use rupa::prelude::*;
use rupa::raw;
use rupa_driver_sqlx::mysql::MySqlExecutor;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::sqlite::SqliteExecutor;
use rupa_driver_sqlx::{Backend, SqlxExecutor};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt as _;
use testcontainers_modules::testcontainers::runners::AsyncRunner as _;

async fn run_time_text_is_not_kept<DB: Backend>(mut exec: SqlxExecutor<DB>) {
    let before = exec.cached_statements();

    raw()
        .sql("SELECT ")
        .sql_unchecked("1")
        .affected()
        .execute(&exec)
        .await
        .expect("affected");
    let collected = raw()
        .sql("SELECT ")
        .sql_unchecked("2")
        .rows::<Vec<i64>>()
        .execute(&exec)
        .await
        .expect("collected");
    let mut streamed = Vec::new();
    let mut rows = raw()
        .sql("SELECT ")
        .sql_unchecked("3")
        .rows::<Vec<i64>>()
        .streamed()
        .execute(&exec);

    while let Some(row) = rows.next().await {
        streamed.push(row.expect("streamed row"));
    }

    drop(rows);

    assert_eq!(collected, vec![2]);
    assert_eq!(streamed, vec![3]);
    assert_eq!(exec.cached_statements(), before, "run-time text is kept");

    raw()
        .sql("SELECT 4")
        .affected()
        .execute(&exec)
        .await
        .expect("static affected");
    raw()
        .sql("SELECT 5")
        .rows::<Vec<i64>>()
        .execute(&exec)
        .await
        .expect("static collected");
    let mut rows = raw()
        .sql("SELECT 6")
        .rows::<Vec<i64>>()
        .streamed()
        .execute(&exec);

    while let Some(row) = rows.next().await {
        row.expect("static streamed row");
    }

    drop(rows);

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
    let exec = PgExecutor::connect(&url).await.expect("connect");

    run_time_text_is_not_kept(exec).await;
}

#[tokio::test]
async fn mysql_run_time_text_is_not_kept() {
    let node = Mysql::default()
        .start()
        .await
        .expect("start mysql container");
    let url = format!(
        "mysql://root@127.0.0.1:{}/test",
        node.get_host_port_ipv4(3306).await.expect("port")
    );
    let mut connected = None;

    for _ in 0..60 {
        match MySqlExecutor::connect(&url).await {
            Ok(exec) => {
                connected = Some(exec);
                break;
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(500)).await,
        }
    }

    run_time_text_is_not_kept(connected.expect("connect")).await;
}
