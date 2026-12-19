//! Streamed results on a real Postgres: the shared `rows_*` cases, the
//! server-side cursor batches inside a transaction are fetched through,
//! whose `CLOSE` a dropped stream leaves owed, and the driver's own error a
//! stream fails with, from the query itself or from a later `FETCH`.

use std::num::NonZeroUsize;

use futures_util::StreamExt;
use rupa::asynchronous::{Executor, Pool, Portal, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row, RowError, SqlType, Value};
use rupa::prelude::*;
use rupa::{Database, DbConfig};
use rupa_conformance::{Harness, NewNote, Note, POSTGRES_DDL};
use rupa_driver_tokio_postgres::{PgError, PgExecutor, PgPool};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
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

/// The cursors rupa declared on `e`'s session.
async fn open_cursors(e: &impl Executor) -> i64 {
    let counts = raw()
        .sql("SELECT count(*)::int8 FROM pg_cursors WHERE name LIKE 'rupa\\_%'")
        .rows::<Vec<Count>>()
        .execute(e)
        .await
        .expect("counted");

    counts[0].0
}

/// Another session, watching the session `pid`.
struct Observer {
    client: tokio_postgres::Client,
    pid: i32,
}

/// The statement the watched session ran last.
async fn last_statement(observer: &Observer) -> String {
    let Observer { client, pid } = observer;

    client
        .query_one("SELECT query FROM pg_stat_activity WHERE pid = $1", &[pid])
        .await
        .expect("the session is listed")
        .get(0)
}

async fn connect(url: &str) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .expect("connect");

    tokio::spawn(connection);

    client
}

#[tokio::test]
async fn rows() {
    let node = Postgres::default()
        .start()
        .await
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().await.expect("host"),
        node.get_host_port_ipv4(5432).await.expect("port")
    );
    let mut h = Pg(PgExecutor::new(connect(&url).await));
    let pid =
        h.0.client()
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .expect("pid")
            .get(0);
    let observer = Observer {
        client: connect(&url).await,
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
    a_column_read_failure_is_a_structured_row_error(&h.0).await;
    let pool = async |size| {
        let config = DbConfig::new(&url).max_connections(size);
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
        let conn = PgExecutor::new(connect(&url).await);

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

/// Inside a transaction, batches come from `FETCH` on a declared cursor;
/// one-row items, and batches outside a transaction, are read lazily from
/// the query itself.
async fn batches_in_a_transaction_use_a_server_cursor(exec: &PgExecutor, observer: &Observer) {
    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = notes_in_twos().execute(&tx);
        let first = open.next().await.expect("a first batch").expect("it reads");

        assert_eq!(first.len(), 2);
        assert!(
            last_statement(observer)
                .await
                .starts_with("FETCH 2 FROM \"rupa_"),
            "a batch is fetched from a cursor"
        );
        assert!(
            select::<Note>().all().execute(&tx).await.is_err(),
            "busy while the cursor is open"
        );
    }

    assert_eq!(open_cursors(&tx).await, 0, "closed before the count");

    let batches: Vec<_> = notes_in_twos().execute(&tx).collect().await;

    assert_eq!(batches.len(), 3);
    assert!(!exec.is_dirty(), "the last batch closed the cursor");
    assert_eq!(open_cursors(&tx).await, 0);

    {
        let mut open = every_note().execute(&tx);

        open.next().await.expect("a first row").expect("it reads");
        assert!(
            last_statement(observer).await.starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    assert!(!exec.is_dirty(), "a lazy result owes nothing");
    tx.commit().await.expect("commit");

    {
        let mut open = notes_in_twos().execute(&exec);

        open.next().await.expect("a first batch").expect("it reads");
        assert!(
            last_statement(observer).await.starts_with("SELECT"),
            "outside a transaction, batches are grouped on the client"
        );
    }
}

/// A batched stream dropped before its end owes its cursor's `CLOSE`: the
/// next statement sends it first, a savepoint's release too, and a commit
/// or rollback makes it unnecessary.
async fn a_dropped_cursor_is_closed_by_the_next_statement(exec: &PgExecutor) {
    async fn drop_after_one_batch(e: &impl Portal) {
        let mut open = notes_in_twos().execute(&e);

        open.next().await.expect("a first batch").expect("it reads");
    }

    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    drop_after_one_batch(&tx).await;
    assert!(exec.is_dirty(), "the CLOSE is owed");
    assert_eq!(
        open_cursors(&tx).await,
        0,
        "the next statement closed it first"
    );
    assert!(!exec.is_dirty());

    let savepoint = tx.begin().await.expect("savepoint");

    drop_after_one_batch(&savepoint).await;
    savepoint.commit().await.expect("released after the CLOSE");
    assert!(!exec.is_dirty());
    assert_eq!(open_cursors(&tx).await, 0);

    drop_after_one_batch(&tx).await;
    tx.commit().await.expect("the commit closes the cursor");
    assert!(!exec.is_dirty());

    let tx = exec.begin().await.expect("begin");

    drop_after_one_batch(&tx).await;
    drop(tx);
    assert!(exec.is_dirty(), "the rollback is owed");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
    assert!(!exec.is_dirty());

    let outside = exec.client().batch_execute("SAVEPOINT probe").await;

    assert!(outside.is_err(), "no transaction is left open");
    assert_eq!(
        select::<Note>()
            .all()
            .execute(exec)
            .await
            .expect("reads")
            .len(),
        5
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

/// A view whose `x` divides by zero on the row `n = 3`, its fourth: read
/// two rows at a time, the first `FETCH` succeeds and the second fails.
const QUOTIENTS: &str = "CREATE OR REPLACE VIEW quotients AS \
     SELECT n::int8 AS n, (1 / (3 - n))::int8 AS x FROM generate_series(0, 5) AS n";

/// A row of the `quotients` view.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "quotients")]
struct Quotient {
    #[id]
    n: i64,
    x: i64,
}

/// A `select` read in batches inside a transaction comes from a declared
/// cursor; a later `FETCH` that fails is the stream's last item, as
/// `PgError::Db` with the server's SQLSTATE, after the batch fetched before
/// it. The rollback closes the cursor.
async fn a_failed_fetch_is_the_drivers_error(exec: &PgExecutor, observer: &Observer) {
    exec.client()
        .batch_execute(QUOTIENTS)
        .await
        .expect("create the view");

    let tx = exec.begin().await.expect("begin");
    let mut open = select::<Quotient>().batches(TWO).execute(&tx);
    let first = open.next().await.expect("a first batch");
    let first_from = last_statement(observer).await;
    let failed = open.next().await.expect("the error is an item");
    let failed_in = last_statement(observer).await;
    let after = open.next().await;

    assert!(
        matches!(&first, Ok(batch) if *batch == [Quotient { n: 0, x: 0 }, Quotient { n: 1, x: 0 }]),
        "{first:?}"
    );
    assert!(
        first_from.starts_with("FETCH 2 FROM \"rupa_"),
        "the first batch is fetched from a declared cursor: {first_from}"
    );
    assert!(divided_by_zero(&failed), "{failed:?}");
    assert!(
        failed_in.starts_with("FETCH 2 FROM \"rupa_"),
        "the next FETCH fails: {failed_in}"
    );
    assert!(after.is_none(), "the error is the last item");

    drop(open);
    tx.rollback()
        .await
        .expect("roll back the failed transaction");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
}
