//! Streamed results on every sqlx backend: the shared `rows_*` cases, the
//! busy contract, what a stream dropped early leaves behind, and on
//! PostgreSQL the server-side cursor batches inside a transaction are
//! fetched through, whose `CLOSE` a dropped stream leaves owed.

use std::num::NonZeroUsize;
use std::time::Duration;

use futures_util::StreamExt;
use rupa::TxError;
use rupa::asynchronous::{Executor, Pool, Portal, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa_conformance::{
    Harness, MYSQL_DDL, NewNote, Note, POSTGRES_DDL, SQLITE_ATTACH, SQLITE_DDL,
};
use rupa_driver_sqlx::mysql::MySqlExecutor;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::sqlite::{SqliteExecutor, SqliteManager, SqlitePool};
use rupa_driver_sqlx::sqlx::{Connection as _, PgConnection};
use rupa_driver_sqlx::{Backend, SqlxExecutor};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::AsyncRunner;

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

fn is_busy<T, E: std::fmt::Display>(result: Result<T, E>) -> bool {
    result.is_err_and(|e| e.to_string() == TxError::Busy.to_string())
}

/// The cases every backend shares, after the conformance suite.
async fn shared<DB: Backend>(h: &mut Sqlx<DB>, many_sql: &'static str) {
    rupa_conformance::run_rows(h).await;

    h.reset().await;
    statements_are_refused_while_a_stream_is_open(&h.exec).await;
    h.reset().await;
    a_large_result_dropped_after_one_row_leaves_the_connection_clean(&h.exec, many_sql).await;
}

/// Every statement path fails with `Busy` while a stream is open, on the
/// task that reads it too, instead of waiting for the lock the stream
/// holds; the stream reads on, and the connection is free once it is
/// dropped.
async fn statements_are_refused_while_a_stream_is_open<DB: Backend>(exec: &SqlxExecutor<DB>) {
    add(exec, 2).await;

    let mut open = exec.rows(every_note());

    open.next().await.expect("a first row").expect("it reads");
    assert!(
        is_busy(select::<Note>().all().execute(exec).await),
        "execute"
    );
    assert!(is_busy(exec.script("SELECT 1").await), "script");
    assert!(is_busy(exec.begin().await), "begin");
    assert!(
        is_busy(
            exec.rows(every_note())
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
        let mut open = exec.rows(many(sql));

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );
    }

    assert!(!exec.is_dirty());
    assert_eq!(exec.rows(many(sql)).count().await, MANY);

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = tx.rows(many(sql));

        assert_eq!(
            open.next().await.expect("a row").expect("it reads"),
            Count(1)
        );
    }

    assert!(!exec.is_dirty());
    add(&tx, 1).await;
    tx.commit().await.expect("commit after the dropped stream");
    assert_eq!(exec.rows(every_note()).count().await, 1);
}

#[tokio::test]
async fn postgres() {
    let node = Postgres::default()
        .start()
        .await
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().await.expect("host"),
        node.get_host_port_ipv4(5432).await.expect("port")
    );
    let mut h = Sqlx {
        exec: PgExecutor::connect(&url).await.expect("connect"),
        ddl: POSTGRES_DDL,
    };
    let pid: i32 = sqlx_scalar(h.exec.connection(), "SELECT pg_backend_pid()").await;
    let mut observer = Observer {
        conn: PgConnection::connect(&url).await.expect("connect"),
        pid,
    };

    shared(&mut h, PG_MANY).await;

    h.reset().await;
    batches_in_a_transaction_use_a_server_cursor(&h.exec, &mut observer).await;
    h.reset().await;
    a_dropped_cursor_is_closed_by_the_next_statement(&h.exec).await;
}

#[tokio::test]
async fn mysql() {
    let node = Mysql::default()
        .start()
        .await
        .expect("start mysql container");
    let url = format!(
        "mysql://root@127.0.0.1:{}/test",
        node.get_host_port_ipv4(3306).await.expect("port")
    );
    let mut exec = None;

    // MySQL restarts once during initialization; retry until it accepts.
    for _ in 0..60 {
        match MySqlExecutor::connect(&url).await {
            Ok(e) => {
                exec = Some(e);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }

    let mut h = Sqlx {
        exec: exec.expect("connect"),
        ddl: MYSQL_DDL,
    };

    h.exec
        .script("SET SESSION cte_max_recursion_depth = 1000000")
        .await
        .expect("deep recursion");
    shared(&mut h, RECURSIVE_MANY).await;
}

#[tokio::test]
async fn sqlite() {
    let exec = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect");

    exec.script(SQLITE_ATTACH).await.expect("attach");

    let mut h = Sqlx {
        exec,
        ddl: SQLITE_DDL,
    };

    shared(&mut h, RECURSIVE_MANY).await;
}

/// Dropping a stream ends its read once sqlx's worker has reset the
/// statement, which it does before the connection's next statement. In
/// shared-cache mode another connection's write to the table waits (sqlx
/// waits for SQLite's unlock notification) while the stream reads it; it
/// goes through once the stream is dropped. The write that timed out still
/// waits on the writer's worker thread and lands too, so two rows are added.
#[tokio::test]
async fn sqlite_a_dropped_stream_ends_its_read() {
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
        let mut open = exec.rows(numbers());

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
    assert_eq!(exec.rows(numbers()).count().await, 1002);
}

/// A checked-out connection and a pool's owned transaction stream on their
/// connection.
#[tokio::test]
async fn sqlite_pooled_connections_stream() {
    let manager = SqliteManager::from_config(&rupa::DbConfig::new("sqlite::memory:"))
        .expect("config")
        .init([SQLITE_ATTACH.to_owned(), SQLITE_DDL.to_owned()]);
    let pool = SqlitePool::new(manager, &rupa::PoolConfig::default())
        .await
        .expect("pool");

    {
        let conn = pool.get().await.expect("checkout");

        add(&conn, 2).await;
        assert_eq!(conn.rows(every_note()).count().await, 2);
    }

    let tx = pool.begin().await.expect("begin");

    add(&tx, 1).await;
    assert_eq!(tx.rows(every_note()).count().await, 3);
    tx.commit().await.expect("commit");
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

async fn sqlx_scalar(conn: &mut PgConnection, sql: &'static str) -> i32 {
    rupa_driver_sqlx::sqlx::query_scalar(sql)
        .fetch_one(conn)
        .await
        .expect("a scalar")
}

/// Another session, watching the session `pid`.
struct Observer {
    conn: PgConnection,
    pid: i32,
}

impl Observer {
    /// The statement the watched session ran last.
    async fn last_statement(&mut self) -> String {
        rupa_driver_sqlx::sqlx::query_scalar("SELECT query FROM pg_stat_activity WHERE pid = $1")
            .bind(self.pid)
            .fetch_one(&mut self.conn)
            .await
            .expect("the session is listed")
    }
}

/// Inside a transaction, batches come from `FETCH` on a declared cursor;
/// one-row items, and batches outside a transaction, are read lazily from
/// the query itself.
async fn batches_in_a_transaction_use_a_server_cursor(exec: &PgExecutor, observer: &mut Observer) {
    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = tx.rows(notes_in_twos());
        let first = open.next().await.expect("a first batch").expect("it reads");

        assert_eq!(first.len(), 2);
        assert!(
            observer
                .last_statement()
                .await
                .starts_with("FETCH 2 FROM \"rupa_"),
            "a batch is fetched from a cursor"
        );
        assert!(
            is_busy(select::<Note>().all().execute(&tx).await),
            "busy while the cursor is open"
        );
    }

    assert_eq!(open_cursors(&tx).await, 0, "closed before the count");

    let batches: Vec<_> = tx.rows(notes_in_twos()).collect().await;

    assert_eq!(batches.len(), 3);
    assert!(!exec.is_dirty(), "the last batch closed the cursor");
    assert_eq!(open_cursors(&tx).await, 0);

    {
        let mut open = tx.rows(every_note());

        open.next().await.expect("a first row").expect("it reads");
        assert!(
            observer.last_statement().await.starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    assert!(!exec.is_dirty(), "a lazy result owes nothing");
    tx.commit().await.expect("commit");

    {
        let mut open = exec.rows(notes_in_twos());

        open.next().await.expect("a first batch").expect("it reads");
        assert!(
            observer.last_statement().await.starts_with("SELECT"),
            "outside a transaction, batches are grouped on the client"
        );
    }
}

/// A batched stream dropped before its end owes its cursor's `CLOSE`: the
/// next statement sends it first, a savepoint's release too, and a commit
/// or rollback makes it unnecessary.
async fn a_dropped_cursor_is_closed_by_the_next_statement(exec: &PgExecutor) {
    async fn drop_after_one_batch(e: &impl Portal) {
        let mut open = e.rows(notes_in_twos());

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
    exec.clean().await.expect("clean sends the CLOSE");
    assert!(!exec.is_dirty());
    assert_eq!(open_cursors(&tx).await, 0);

    drop_after_one_batch(&tx).await;
    drop(tx);
    assert!(exec.is_dirty(), "the rollback is owed");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
    assert!(!exec.is_dirty());
    assert!(
        exec.script("SAVEPOINT probe").await.is_err(),
        "no transaction is left open"
    );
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
