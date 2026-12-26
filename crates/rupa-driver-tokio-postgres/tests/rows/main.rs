//! Streamed results on a real Postgres: the shared `rows_*` cases, the
//! server-side cursor batches inside a transaction are fetched through,
//! whose `CLOSE` a dropped stream leaves owed, and the driver's own error a
//! stream fails with, from the query itself or from a later `FETCH`.

#[path = "../common/mod.rs"]
mod common;
mod cursor;
mod first;

use std::num::NonZeroUsize;

use common::{Count, Server};
use cursor::{
    Observer, a_dropped_cursor_is_closed_by_the_next_statement,
    a_failed_fetch_is_the_drivers_error, batches_in_a_transaction_use_a_server_cursor,
    open_cursors,
};
use first::{
    a_query_that_fails_on_its_first_row_fails_once, a_stream_dropped_while_its_first_batch_runs,
    rows_around_a_statement_beside_them,
};
use futures_util::StreamExt;
use rupa::asynchronous::{Executor, Pool, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row, RowError, SqlType, Value};
use rupa::prelude::*;
use rupa::{Database, DbConfig};
use rupa_conformance::{Harness, NewNote, Note, POSTGRES_DDL};
use rupa_driver_tokio_postgres::{PgError, PgExecutor, PgPool};
use tokio_postgres::error::SqlState;

const TWO: NonZeroUsize = NonZeroUsize::new(2).expect("two is not zero");

struct Pg(PgExecutor);

impl Harness for Pg {
    type Exec = PgExecutor;

    async fn reset(&mut self) {
        self.0.clean().await.expect("clean");
        self.0
            .client()
            .batch_execute(POSTGRES_DDL)
            .await
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut PgExecutor {
        &mut self.0
    }
}

fn notes_in_twos() -> Query<impl futures_util::Stream<Item = Vec<Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batches(TWO)
}

fn every_note() -> Query<impl futures_util::Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

async fn add(e: &impl Executor, count: usize) {
    for n in 1..=count {
        let note = NewNote {
            title: format!("n{n}"),
            pinned: false,
        };

        insert::<Note>()
            .value(&note)
            .affected()
            .execute(e)
            .await
            .expect("insert");
    }
}

#[tokio::test]
async fn rows() {
    let server = Server::start().await;
    let url = server.url.as_str();
    let mut h = Pg(PgExecutor::new(server.client().await));
    let pid =
        h.0.client()
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .expect("pid")
            .get(0);
    let observer = Observer {
        client: server.client().await,
        pid,
    };

    rupa_conformance::run_rows(&mut h).await;
    rupa_conformance::run_run_time_text(&mut h).await;

    h.reset().await;
    batches_in_a_transaction_use_a_server_cursor(&h.0, &observer).await;
    h.reset().await;
    a_dropped_cursor_is_closed_by_the_next_statement(&h.0).await;
    h.reset().await;
    a_lazy_result_dropped_early_leaves_the_connection_clean(&h.0).await;
    h.reset().await;
    a_failure_mid_stream_is_the_drivers_error(&h.0).await;
    a_failed_fetch_is_the_drivers_error(&h.0, &observer).await;
    a_query_that_fails_on_its_first_row_fails_once(&h.0, &observer).await;
    a_stream_dropped_while_its_first_batch_runs(&h.0, &observer).await;
    rows_around_a_statement_beside_them(&h.0).await;
    a_column_read_failure_is_a_structured_row_error(&h.0).await;
    let pool = async |size| {
        let config = DbConfig::new(url).max_connections(size);
        let pool = PgPool::connect(&config).await.expect("pool");

        pool.get()
            .await
            .expect("checkout")
            .client()
            .batch_execute(POSTGRES_DDL)
            .await
            .expect("reset schema");

        pool
    };

    rupa_conformance::run_pool_rows(pool).await;
    rupa_conformance::loads_on_one_checkout(pool(2).await).await;
    rupa_conformance::run_single_rows(async || {
        let conn = PgExecutor::new(server.client().await);

        conn.client()
            .batch_execute(POSTGRES_DDL)
            .await
            .expect("reset schema");

        Database::single(conn)
    })
    .await;
}

/// A row with one `int2` column.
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
/// structured `RowError` naming the column, the type and the column's
/// Postgres type, not the value.
async fn a_column_read_failure_is_a_structured_row_error(exec: &PgExecutor) {
    async fn first(exec: &PgExecutor, sql: &'static str) -> Result<Small, PgError> {
        let mut items = raw()
            .sql(sql)
            .rows::<Vec<Small>>()
            .streamed()
            .execute(&exec);

        items.next().await.expect("an item")
    }

    let fits = first(exec, "SELECT 5::int2").await;
    let text = first(exec, "SELECT 'not a number'::text").await;
    let large = first(exec, "SELECT 70000::int4").await;

    assert!(matches!(fits, Ok(Small(5))), "{fits:?}");
    assert!(
        matches!(
            &text,
            Err(PgError::Result(ResultError::Row(RowError::Mismatch {
                index: 0,
                want: SqlType::I16,
                found,
            }))) if found == "text"
        ),
        "{text:?}"
    );
    assert!(
        matches!(
            large,
            Err(PgError::Result(ResultError::Row(RowError::OutOfRange {
                index: 0,
                want: SqlType::I16,
                value: 70_000,
            })))
        ),
        "{large:?}"
    );
}

/// A lazy result dropped long before its end: the next statement's answer
/// is its own, not a leftover row.
async fn a_lazy_result_dropped_early_leaves_the_connection_clean(exec: &PgExecutor) {
    let many = || {
        raw()
            .sql("SELECT generate_series(1, 100000)::int8")
            .rows::<Vec<Count>>()
            .streamed()
    };

    {
        let mut open = many().execute(&exec);

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );
    }

    assert!(!exec.is_dirty());
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the next statement reads its own answer"
    );
    assert_eq!(many().execute(&exec).count().await, 100_000);
}

/// Five rows, the third of which divides by zero: Postgres fails while it
/// produces the result, after the rows before it.
const DIVIDES_BY_ZERO: &str = "SELECT (1 / (3 - x))::int8 FROM generate_series(1, 5) x";

/// Whether `item` is Postgres's division-by-zero error, as the driver's own
/// `PgError::Db`.
fn divided_by_zero<T>(item: &Result<T, PgError>) -> bool {
    matches!(
        item,
        Err(PgError::Db(e)) if e.code() == Some(&SqlState::DIVISION_BY_ZERO)
    )
}

/// A failure mid-stream is the stream's last item, as the error the
/// buffered path returns: `PgError::Db` with the server's SQLSTATE, read
/// lazily outside a transaction and inside one. Raw SQL is no `select`, so
/// it declares no cursor: its batches are grouped on the client (a failed
/// `FETCH` is [`a_failed_fetch_is_the_drivers_error`]).
async fn a_failure_mid_stream_is_the_drivers_error(exec: &PgExecutor) {
    let query = || raw().sql(DIVIDES_BY_ZERO).rows::<Vec<Count>>();
    let buffered = query().execute(exec).await;
    let lazy: Vec<_> = query().streamed().execute(&exec).collect().await;

    assert!(divided_by_zero(&buffered), "{buffered:?}");
    assert!(lazy.last().is_some_and(divided_by_zero), "{lazy:?}");
    assert!(
        lazy[..lazy.len() - 1].iter().all(Result::is_ok),
        "only the last item fails: {lazy:?}"
    );
    assert!(!exec.is_dirty(), "the failed result owes nothing");

    let tx = exec.begin().await.expect("begin");
    let declared: Vec<_> = query().batches(TWO).execute(&tx).collect().await;

    assert_eq!(declared.len(), 2, "one batch, then the error: {declared:?}");
    assert!(
        matches!(&declared[0], Ok(batch) if *batch == [Count(0), Count(1)]),
        "the rows before the failure form the first batch: {declared:?}"
    );
    assert!(divided_by_zero(&declared[1]), "{declared:?}");
    tx.rollback()
        .await
        .expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec).await, 0, "no cursor was declared");
}
