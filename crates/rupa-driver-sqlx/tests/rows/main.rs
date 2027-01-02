//! Streamed results on every sqlx backend: the shared `rows_*` cases, the
//! busy contract, what a stream dropped early leaves behind, and on
//! PostgreSQL the server-side cursor batches inside a transaction are
//! fetched through, whose `CLOSE` a dropped stream leaves owed; and the
//! driver's own error a stream fails with.

use std::num::NonZeroUsize;

use futures_util::StreamExt;
use rupa::asynchronous::{Executor, Pool, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row, RowError, SqlType, Value};
use rupa::prelude::*;
use rupa::{Database, DbConfig, TxError};
use rupa_conformance::{Harness, NewNote, Note};
use rupa_driver_sqlx::{Backend, PoolBackend, SqlxError, SqlxExecutor, SqlxPool};

#[path = "../common/mod.rs"]
mod common;
mod first_fetch;
mod mysql;
mod observer;
mod postgres;
mod sqlite;

const TWO: NonZeroUsize = NonZeroUsize::new(2).expect("two is not zero");

const MANY: usize = 100_000;

/// A backend's executor and the DDL that resets its schema.
struct Sqlx<DB: Backend> {
    exec: SqlxExecutor<DB>,
    ddl: &'static str,
}

impl<DB: Backend> Harness for Sqlx<DB> {
    type Exec = SqlxExecutor<DB>;

    async fn reset(&mut self) {
        self.exec.clean().await.expect("clean");
        self.exec.script(self.ddl).await.expect("reset schema");
    }

    fn exec(&mut self) -> &mut SqlxExecutor<DB> {
        &mut self.exec
    }
}

/// The one integer column of a row.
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

fn notes_in_twos() -> Query<impl futures_util::Stream<Item = Vec<Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batches(TWO)
}

fn every_note() -> Query<impl futures_util::Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

/// `MANY` rows, from a query each engine computes as it is read.
fn many(sql: &'static str) -> Query<impl futures_util::Stream<Item = Count>> {
    raw().sql(sql).rows::<Vec<Count>>().streamed()
}

const PG_MANY: &str = "SELECT generate_series(1, 100000)::int8";

const RECURSIVE_MANY: &str = "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 100000) \
     SELECT n FROM c";

/// A query of five rows whose third the engine fails to compute while the
/// result is read, and the code its error carries.
#[derive(Clone, Copy)]
struct Fails {
    sql: &'static str,
    code: &'static str,
}

/// Division by zero: `22012`.
const PG_FAILS: Fails = Fails {
    sql: "SELECT (1 / (3 - x))::int8 FROM generate_series(1, 5) x",
    code: "22012",
};

/// `'{'` is not JSON: `ER_INVALID_JSON_TEXT_IN_PARAM`, SQLSTATE `22032`.
const MYSQL_FAILS: Fails = Fails {
    sql: "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5) \
          SELECT n, JSON_EXTRACT(CASE WHEN n = 3 THEN '{' ELSE '1' END, '$') FROM c",
    code: "22032",
};

/// `json('{')` is malformed: `SQLITE_ERROR`.
const SQLITE_FAILS: Fails = Fails {
    sql: "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5) \
          SELECT n, json(CASE WHEN n = 3 THEN '{' ELSE '1' END) FROM c",
    code: "1",
};

/// The database's own error code, if `item` failed with the database's
/// error as `SqlxError::Db`.
fn database_code<T>(item: &Result<T, SqlxError>) -> Option<String> {
    match item {
        Err(SqlxError::Db(e)) => Some(e.as_database_error()?.code()?.into_owned()),
        _ => None,
    }
}

async fn add(e: &impl Executor, count: usize) {
    for n in 1..=count {
        let note = NewNote {
            title: format!("n{n}"),
            pinned: false,
        };

        insert::<Note>()
            .values(&note)
            .affected()
            .execute(e)
            .await
            .expect("insert");
    }
}

fn is_busy<T, E: std::fmt::Display>(result: Result<T, E>) -> bool {
    result.is_err_and(|e| e.to_string() == TxError::Busy.to_string())
}

/// The cases every backend shares, after the conformance suite.
async fn shared<DB: Backend>(h: &mut Sqlx<DB>, many_sql: &'static str, fails: Fails) {
    rupa_conformance::run_rows(h).await;
    rupa_conformance::run_run_time_text(h).await;

    h.reset().await;
    statements_are_refused_while_a_stream_is_open(&h.exec).await;
    h.reset().await;
    a_large_result_dropped_after_one_row_leaves_the_connection_clean(&h.exec, many_sql).await;
    h.reset().await;
    a_failure_mid_stream_is_the_drivers_error(&h.exec, fails).await;
    a_column_read_failure_is_a_structured_row_error(&h.exec).await;
}

/// A row with one `i16` column.
#[derive(Debug, PartialEq)]
struct Small(i16);

impl FromRow for Small {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I16)? {
            Value::I16(n) => Ok(Small(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

/// A streamed column that cannot be read as the field's type fails with a
/// structured `RowError` naming the column and the type, not the value.
async fn a_column_read_failure_is_a_structured_row_error<DB: Backend>(exec: &SqlxExecutor<DB>) {
    async fn first<DB: Backend>(
        exec: &SqlxExecutor<DB>,
        sql: &'static str,
    ) -> Result<Small, SqlxError> {
        let mut items = raw()
            .sql(sql)
            .rows::<Vec<Small>>()
            .streamed()
            .execute(&exec);

        items.next().await.expect("an item")
    }

    let fits = first(exec, "SELECT 5").await;
    let text = first(exec, "SELECT 'not a number'").await;
    let large = first(exec, "SELECT 70000").await;

    assert!(matches!(fits, Ok(Small(5))), "{fits:?}");
    assert!(
        matches!(
            text,
            Err(SqlxError::Result(ResultError::Row(RowError::Mismatch {
                index: 0,
                want: SqlType::I16,
                ..
            })))
        ),
        "{text:?}"
    );
    assert!(
        matches!(
            large,
            Err(SqlxError::Result(ResultError::Row(RowError::OutOfRange {
                index: 0,
                want: SqlType::I16,
                value: 70_000,
            })))
        ),
        "{large:?}"
    );
}

/// A row the engine fails to compute mid-stream is the stream's last item,
/// as the driver's own error with the code the buffered path returns.
async fn a_failure_mid_stream_is_the_drivers_error<DB: Backend>(
    exec: &SqlxExecutor<DB>,
    fails: Fails,
) {
    let query = || raw().sql(fails.sql).rows::<Vec<Count>>();
    let buffered = query().execute(exec).await;
    let streamed: Vec<_> = query().streamed().execute(&exec).collect().await;

    assert_eq!(
        database_code(&buffered).as_deref(),
        Some(fails.code),
        "{buffered:?}"
    );
    assert_eq!(
        streamed.last().and_then(database_code).as_deref(),
        Some(fails.code),
        "{streamed:?}"
    );
    assert!(
        streamed[..streamed.len() - 1].iter().all(Result::is_ok),
        "only the last item fails: {streamed:?}"
    );
    assert!(!exec.is_dirty(), "the failed result owes nothing");
    assert!(
        select::<Note>()
            .all()
            .execute(exec)
            .await
            .expect("its own answer")
            .is_empty()
    );
}

/// Every statement path fails with `Busy` while a stream is open, on the
/// task that reads it too, instead of waiting for the lock the stream
/// holds; the stream reads on, and the connection is free once it is
/// dropped.
async fn statements_are_refused_while_a_stream_is_open<DB: Backend>(exec: &SqlxExecutor<DB>) {
    add(exec, 2).await;

    let mut open = every_note().execute(&exec);

    open.next().await.expect("a first row").expect("it reads");
    assert!(
        is_busy(select::<Note>().all().execute(exec).await),
        "execute"
    );
    assert!(is_busy(exec.script("SELECT 1").await), "script");
    assert!(is_busy(exec.begin().await), "begin");
    assert!(
        is_busy(
            every_note()
                .execute(&exec)
                .next()
                .await
                .expect("the failure is an item")
        ),
        "a second stream"
    );
    assert_eq!(open.count().await, 1, "the stream reads on");
    assert_eq!(
        select::<Note>()
            .all()
            .execute(exec)
            .await
            .expect("free")
            .len(),
        2
    );
}

/// A large result dropped after its first row, in and out of a
/// transaction: nothing is owed, and the next statement reads its own
/// answer.
async fn a_large_result_dropped_after_one_row_leaves_the_connection_clean<DB: Backend>(
    exec: &SqlxExecutor<DB>,
    sql: &'static str,
) {
    {
        let mut open = many(sql).execute(&exec);

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );
    }

    assert!(!exec.is_dirty());
    assert_eq!(many(sql).execute(&exec).count().await, MANY);

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = many(sql).execute(&tx);

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );
    }

    assert!(!exec.is_dirty());
    add(&tx, 1).await;
    tx.commit().await.expect("commit after the dropped stream");
    assert_eq!(every_note().execute(&exec).count().await, 1);
}

/// A query with `#[loaded]` fields on a pool of `url`, reset with `ddl`.
async fn loads_on_a_pool<DB: PoolBackend>(url: &str, ddl: &'static str) {
    let pool = SqlxPool::<DB>::connect(&DbConfig::new(url).max_connections(2))
        .await
        .expect("pool");

    pool.get()
        .await
        .expect("checkout")
        .script(ddl)
        .await
        .expect("reset schema");
    rupa_conformance::loads_on_one_checkout(pool).await;
}

/// The streamed-result cases on pools of `url`, reset with `ddl`.
async fn on_pools<DB: PoolBackend>(url: &str, ddl: &'static str) {
    rupa_conformance::run_pool_rows(async |size| {
        let pool = SqlxPool::<DB>::connect(&DbConfig::new(url).max_connections(size))
            .await
            .expect("pool");

        pool.get()
            .await
            .expect("checkout")
            .script(ddl)
            .await
            .expect("reset schema");

        pool
    })
    .await;
}

/// The streamed-result cases on one connection of `url` shared through
/// `Database::single`, set up with `scripts`.
async fn on_single<DB: Backend>(url: &str, scripts: &[&str]) {
    rupa_conformance::run_single_rows(async || {
        let exec = SqlxExecutor::<DB>::connect(url).await.expect("connect");

        for script in scripts {
            exec.script(script).await.expect("set up the schema");
        }

        Database::single(exec)
    })
    .await;
}
