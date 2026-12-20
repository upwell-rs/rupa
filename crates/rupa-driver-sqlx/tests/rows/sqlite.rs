//! Streamed results on SQLite through sqlx: the shared `rows_*` cases, pools,
//! and what a stream dropped early leaves behind.

use std::time::Duration;

use crate::{Count, RECURSIVE_MANY, SQLITE_FAILS, Sqlx, add, every_note, on_single, shared};
use futures_util::StreamExt;
use rupa::asynchronous::{Pool, Transaction, Transactional};
use rupa::prelude::*;
use rupa::{DbConfig, PoolConfig};
use rupa_conformance::{SQLITE_ATTACH, SQLITE_DDL};
use rupa_driver_sqlx::sqlite::{SqliteExecutor, SqliteManager, SqlitePool};
use rupa_driver_sqlx::sqlx;

#[tokio::test]
async fn rows() {
    let exec = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect");

    exec.script(SQLITE_ATTACH).await.expect("attach");

    let mut h = Sqlx {
        exec,
        ddl: SQLITE_DDL,
    };

    shared(&mut h, RECURSIVE_MANY, SQLITE_FAILS).await;
    on_single::<sqlx::Sqlite>("sqlite::memory:", &[SQLITE_ATTACH, SQLITE_DDL]).await;
}

/// The pool cases on a file: an in-memory database is one connection's
/// own, and the pool cases need two that share it.
#[tokio::test]
async fn pools() {
    let dir = std::env::temp_dir().join(format!("rupa-sqlx-pool-rows-{}", std::process::id()));
    let main = dir.join("app.db");
    let attach = format!(
        "ATTACH DATABASE '{}' AS conformance;",
        dir.join("conformance.db").display()
    );
    let url = format!("sqlite://{}?mode=rwc", main.display());

    std::fs::create_dir_all(&dir).expect("a temporary directory");
    rupa_conformance::run_pool_rows(async |size| {
        let manager = SqliteManager::from_config(&DbConfig::new(&url))
            .expect("a manager")
            .init([attach.as_str().into()]);
        let pool = SqlitePool::new(manager, &PoolConfig::default().max_size(size))
            .await
            .expect("pool");

        pool.get()
            .await
            .expect("checkout")
            .script(SQLITE_DDL)
            .await
            .expect("reset schema");

        pool
    })
    .await;
    std::fs::remove_dir_all(&dir).expect("removed");
}

/// Dropping a stream ends its read once sqlx's worker has reset the
/// statement, which it does before the connection's next statement. In
/// shared-cache mode another connection's write to the table waits (sqlx
/// waits for SQLite's unlock notification) while the stream reads it; it
/// goes through once the stream is dropped. The write that timed out still
/// waits on the writer's worker thread and lands too, so two rows are added.
#[tokio::test]
async fn a_dropped_stream_ends_its_read() {
    let url = "sqlite:file:rupa_rows_sqlx_dropped_stream?mode=memory&cache=shared";
    let exec = SqliteExecutor::connect(url).await.expect("connect");
    let writer = SqliteExecutor::connect(url).await.expect("connect");
    let insert = "INSERT INTO numbers VALUES (0)";
    let numbers = || {
        raw()
            .sql("SELECT n FROM numbers ORDER BY n")
            .rows::<Vec<Count>>()
            .streamed()
    };

    writer
        .script(
            "CREATE TABLE numbers (n INTEGER); \
             INSERT INTO numbers WITH RECURSIVE c(n) AS \
             (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 1000) SELECT n FROM c;",
        )
        .await
        .expect("schema");

    {
        let mut open = numbers().execute(&exec);

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );

        let waited = tokio::time::timeout(Duration::from_millis(200), writer.script(insert)).await;

        assert!(waited.is_err(), "the open stream still reads the table");
    }

    exec.script("SELECT 1").await.expect("the next statement");
    tokio::time::timeout(Duration::from_secs(10), writer.script(insert))
        .await
        .expect("the dropped stream's read is over")
        .expect("written");
    assert_eq!(numbers().execute(&exec).count().await, 1002);
}

/// A checked-out connection and a pool's owned transaction stream on their
/// connection.
#[tokio::test]
async fn pooled_connections_stream() {
    let manager = SqliteManager::from_config(&rupa::DbConfig::new("sqlite::memory:"))
        .expect("config")
        .init([SQLITE_ATTACH.to_owned(), SQLITE_DDL.to_owned()]);
    let pool = SqlitePool::new(manager, &rupa::PoolConfig::default())
        .await
        .expect("pool");

    {
        let conn = pool.get().await.expect("checkout");

        add(&conn, 2).await;
        assert_eq!(every_note().execute(&conn).count().await, 2);
    }

    let tx = pool.begin().await.expect("begin");

    add(&tx, 1).await;
    assert_eq!(every_note().execute(&tx).count().await, 3);
    tx.commit().await.expect("commit");
}
