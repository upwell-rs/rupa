//! Streamed results on every sqlx backend: the shared `rows_*` cases, the
//! busy contract, what a stream dropped early leaves behind, and on
//! PostgreSQL the server-side cursor batches inside a transaction are
//! fetched through, whose `CLOSE` a dropped stream leaves owed; and the
//! driver's own error a stream fails with.

use std::cell::Cell;
use std::future::poll_fn;
use std::num::NonZeroUsize;
use std::task::Poll;
use std::time::Duration;

use futures_util::StreamExt;
use rupa::asynchronous::{Executor, Pool, Portal, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row, RowError, SqlType, Value};
use rupa::prelude::*;
use rupa::{Database, DbConfig, PoolConfig, TxError};
use rupa_conformance::{
    Harness, MYSQL_DDL, NewNote, Note, POSTGRES_DDL, SQLITE_ATTACH, SQLITE_DDL,
};
use rupa_driver_sqlx::mysql::MySqlExecutor;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::sqlite::{SqliteExecutor, SqliteManager, SqlitePool};
use rupa_driver_sqlx::sqlx::{Connection as _, PgConnection};
use rupa_driver_sqlx::{Backend, PoolBackend, SqlxError, SqlxExecutor, SqlxPool, sqlx};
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

    on_pools::<sqlx::Postgres>(&url, POSTGRES_DDL).await;
    loads_on_a_pool::<sqlx::Postgres>(&url, POSTGRES_DDL).await;
    on_single::<sqlx::Postgres>(&url, &[POSTGRES_DDL]).await;
    let pid: i32 = sqlx_scalar(h.exec.connection(), "SELECT pg_backend_pid()").await;
    let mut observer = Observer {
        conn: PgConnection::connect(&url).await.expect("connect"),
        pid,
    };

    shared(&mut h, PG_MANY, PG_FAILS).await;

    h.reset().await;
    batches_in_a_transaction_use_a_server_cursor(&h.exec, &mut observer).await;
    h.reset().await;
    a_dropped_cursor_is_closed_by_the_next_statement(&h.exec).await;
    h.reset().await;
    a_failed_fetch_is_the_drivers_error(&h.exec, &mut observer).await;
    h.reset().await;
    tokio::time::timeout(
        Duration::from_secs(30),
        a_stream_waits_for_the_statements_that_passed_their_check(&h.exec, &mut observer),
    )
    .await
    .expect("nothing deadlocks");
}

/// A row whose columns are not read.
struct Done;

impl FromRow for Done {
    fn from_row(_: &dyn Row) -> Result<Self, ResultError> {
        Ok(Done)
    }
}

/// Resolves once `condition` holds, polling it each time the task is.
async fn until(condition: impl Fn() -> bool) {
    poll_fn(|cx| {
        if condition() {
            return Poll::Ready(());
        }

        cx.waker().wake_by_ref();

        Poll::Pending
    })
    .await;
}

/// The busy contract across futures, on one task: the async counterpart
/// of `rupa_conformance::busy_sync`.
///
/// 1. A statement, P, waits inside PostgreSQL for an advisory lock the
///    observer holds, with the connection locked.
/// 2. An insert, W, passes its busy check and waits for the connection.
/// 3. A stream opens: it waits for P and W, without the connection.
/// 4. A statement started now fails at once, though P still runs.
/// 5. Released, P and W finish, then the stream reads, W's note included.
///    Holding the stream, its future waits for W's answer (had W waited
///    for the stream, this would deadlock), and a later statement fails.
///
/// Two notes are inserted first, so the stream is still open after its
/// first row. One task polls them all, so W's count and check happen in
/// one poll: unlike on threads, W always passes its check before the
/// stream enters.
async fn a_stream_waits_for_the_statements_that_passed_their_check(
    exec: &PgExecutor,
    observer: &mut Observer,
) {
    add(exec, 2).await;

    let before = select::<Note>()
        .all()
        .execute(exec)
        .await
        .expect("counted")
        .len();
    let gate = exec.gate();
    let paused = Cell::new(false);
    let answer = Cell::new(None);

    observer.advisory("SELECT pg_advisory_lock(4242)").await;

    let statement = async {
        raw()
            .sql("SELECT pg_advisory_xact_lock(4242)")
            .rows::<Vec<Done>>()
            .execute(exec)
            .await
            .expect("locks once released");
    };
    let writer = async {
        let note = NewNote {
            title: "waiting".into(),
            pinned: false,
        };

        until(|| paused.get()).await;
        answer.set(Some(
            insert::<Note>().value(&note).affected().execute(exec).await,
        ));
    };
    let reader = async {
        until(|| gate.running() == 2).await;

        let mut open = every_note().execute(&exec);
        let first = open.next().await;

        let waited_for = poll_fn(|cx| match answer.take() {
            Some(answered) => Poll::Ready(answered),
            None => {
                cx.waker().wake_by_ref();

                Poll::Pending
            }
        })
        .await;
        let later = select::<Note>().all().execute(exec).await.map(drop);
        let read = usize::from(first.is_some_and(|note| note.is_ok())) + open.count().await;

        (waited_for, later, read)
    };
    let control = async {
        while !observer.waits_for_a_lock().await {
            tokio::task::yield_now().await;
        }

        paused.set(true);
        until(|| gate.is_reading()).await;

        let refused = select::<Note>().all().execute(exec).await.map(drop);

        observer.advisory("SELECT pg_advisory_unlock(4242)").await;

        refused
    };
    let ((), (), (waited_for, later, read), refused) =
        futures_util::future::join4(statement, writer, reader, control).await;

    assert!(
        matches!(refused, Err(SqlxError::Tx(TxError::Busy))),
        "a statement after the stream entered fails at once: {refused:?}"
    );
    assert!(
        matches!(later, Err(SqlxError::Tx(TxError::Busy))),
        "a statement while the stream is open fails at once: {later:?}"
    );
    assert!(
        matches!(waited_for, Ok(1)),
        "the statement that passed its check ran: {waited_for:?}"
    );
    assert_eq!(
        read,
        before + 1,
        "the stream read after the statement finished"
    );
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
/// PostgreSQL's own error (`SqlxError::Db`, SQLSTATE `22012`), after the
/// batch fetched before it. The rollback closes the cursor.
///
/// Raw SQL is no `select` and declares no cursor, so the query is the
/// DSL's, over a view that fails on its fourth row.
async fn a_failed_fetch_is_the_drivers_error(exec: &PgExecutor, observer: &mut Observer) {
    exec.script(QUOTIENTS).await.expect("create the view");

    let tx = exec.begin().await.expect("begin");
    let mut open = select::<Quotient>().batches(TWO).execute(&tx);
    let first = open.next().await.expect("a first batch");
    let first_from = observer.last_statement().await;
    let failed = open.next().await.expect("the error is an item");
    let failed_in = observer.last_statement().await;
    let after = open.next().await;

    assert!(
        matches!(&first, Ok(batch) if *batch == [Quotient { n: 0, x: 0 }, Quotient { n: 1, x: 0 }]),
        "{first:?}"
    );
    assert!(
        first_from.starts_with("FETCH 2 FROM \"rupa_"),
        "the first batch is fetched from a declared cursor: {first_from}"
    );
    assert_eq!(
        database_code(&failed).as_deref(),
        Some(PG_FAILS.code),
        "{failed:?}"
    );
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
    shared(&mut h, RECURSIVE_MANY, MYSQL_FAILS).await;
    on_pools::<sqlx::MySql>(&url, MYSQL_DDL).await;
    loads_on_a_pool::<sqlx::MySql>(&url, MYSQL_DDL).await;
    on_single::<sqlx::MySql>(&url, &[MYSQL_DDL]).await;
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

    shared(&mut h, RECURSIVE_MANY, SQLITE_FAILS).await;
    on_single::<sqlx::Sqlite>("sqlite::memory:", &[SQLITE_ATTACH, SQLITE_DDL]).await;
}

/// The pool cases on a file: an in-memory database is one connection's
/// own, and the pool cases need two that share it.
#[tokio::test]
async fn sqlite_pools() {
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
        assert_eq!(every_note().execute(&conn).count().await, 2);
    }

    let tx = pool.begin().await.expect("begin");

    add(&tx, 1).await;
    assert_eq!(every_note().execute(&tx).count().await, 3);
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

    /// Whether the watched session waits for a lock.
    async fn waits_for_a_lock(&mut self) -> bool {
        rupa_driver_sqlx::sqlx::query_scalar(
            "SELECT wait_event_type IS NOT DISTINCT FROM 'Lock' FROM pg_stat_activity WHERE pid = $1",
        )
        .bind(self.pid)
        .fetch_one(&mut self.conn)
        .await
        .expect("the session is listed")
    }

    /// Takes or releases an advisory lock on the observer's own session.
    async fn advisory(&mut self, sql: &'static str) {
        rupa_driver_sqlx::sqlx::query(sql)
            .execute(&mut self.conn)
            .await
            .expect("the advisory lock statement runs");
    }
}

/// Inside a transaction, batches come from `FETCH` on a declared cursor;
/// one-row items, and batches outside a transaction, are read lazily from
/// the query itself.
async fn batches_in_a_transaction_use_a_server_cursor(exec: &PgExecutor, observer: &mut Observer) {
    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = notes_in_twos().execute(&tx);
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

    let batches: Vec<_> = notes_in_twos().execute(&tx).collect().await;

    assert_eq!(batches.len(), 3);
    assert!(!exec.is_dirty(), "the last batch closed the cursor");
    assert_eq!(open_cursors(&tx).await, 0);

    {
        let mut open = every_note().execute(&tx);

        open.next().await.expect("a first row").expect("it reads");
        assert!(
            observer.last_statement().await.starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    assert!(!exec.is_dirty(), "a lazy result owes nothing");
    tx.commit().await.expect("commit");

    {
        let mut open = notes_in_twos().execute(&exec);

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
