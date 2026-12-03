//! Streamed results on SQLite: the shared `rows_*` cases, the busy contract
//! across threads, what a stream dropped early leaves behind, and the typed
//! errors a stream fails with.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rupa::core::{ResultError, Row, RowError, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Pool, Transaction, Transactional, TxConnection};
use rupa::{PoolConfig, TxError};
use rupa_conformance::{NewNote, Note, SQLITE_ATTACH, SQLITE_DDL, SyncHarness, SyncPause};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};
use rusqlite::{Connection, OpenFlags};

struct Sqlite(SqliteExecutor);

impl SyncHarness for Sqlite {
    type Exec = SqliteExecutor;

    fn reset(&mut self) {
        self.0.clean().expect("clean");
        self.0
            .connection()
            .execute_batch(SQLITE_DDL)
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut SqliteExecutor {
        &mut self.0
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

const MANY: i64 = 100_000;

/// `MANY` rows, computed as they are stepped.
fn many() -> Query<impl Iterator<Item = Count>> {
    raw()
        .sql(
            "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 100000) \
             SELECT n FROM c",
        )
        .rows::<Vec<Count>>()
        .streamed()
}

fn every_note() -> Query<impl Iterator<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

fn executor() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection()
        .execute_batch(SQLITE_ATTACH)
        .expect("attach");
    exec.connection().execute_batch(SQLITE_DDL).expect("schema");

    exec
}

fn add(e: &impl rupa::sync::Executor, count: usize) {
    for n in 1..=count {
        insert::<Note>()
            .value(&NewNote {
                title: format!("n{n}"),
                pinned: false,
            })
            .affected()
            .execute(e)
            .expect("insert");
    }
}

#[test]
fn conformance() {
    let mut h = Sqlite(executor());

    rupa_conformance::run_rows_sync(&mut h);
}

/// Another thread's statement fails while a stream is open, instead of
/// waiting for the lock the stream holds.
#[test]
fn another_thread_is_refused_while_a_stream_is_open() {
    let exec = executor();

    add(&exec, 2);

    let mut open = every_note().execute(&exec);

    open.next().expect("a first row").expect("it reads");

    let refused = thread::scope(|s| {
        s.spawn(|| select::<Note>().all().execute(&exec))
            .join()
            .expect("the thread ran")
    });

    assert_eq!(
        refused.expect_err("busy").to_string(),
        TxError::Busy.to_string()
    );
    assert_eq!(open.count(), 1, "the stream reads on");
    assert_eq!(
        select::<Note>().all().execute(&exec).expect("free").len(),
        2
    );
}

/// Set by [`waiting`] once a statement waits for a lock, cleared by
/// [`Locked::hold`].
static WAITING: AtomicBool = AtomicBool::new(false);

/// A busy handler that records the wait and retries every millisecond,
/// until the lock is released (or the case's deadline ends the process).
fn waiting(_attempts: i32) -> bool {
    WAITING.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(1));

    true
}

/// A statement SQLite holds at the exclusive lock another connection keeps
/// on the `conformance` file.
struct Locked(Mutex<Connection>);

impl SyncPause<SqliteExecutor> for Locked {
    fn hold(&self) {
        WAITING.store(false, Ordering::SeqCst);
        self.0
            .lock()
            .expect("the holder")
            .execute_batch("BEGIN EXCLUSIVE")
            .expect("locked");
    }

    fn statement(&self, exec: &SqliteExecutor) {
        select::<Note>()
            .all()
            .execute(exec)
            .expect("reads once the lock is released");
    }

    fn wait_until_paused(&self) {
        while !WAITING.load(Ordering::SeqCst) {
            thread::yield_now();
        }
    }

    fn release(&self) {
        self.0
            .lock()
            .expect("the holder")
            .execute_batch("COMMIT")
            .expect("released");
    }
}

/// The `conformance` database file, removed with its journal when the test
/// ends.
struct TempDb(PathBuf);

impl TempDb {
    fn remove(&self) {
        for suffix in ["", "-journal"] {
            // A file that was never created has nothing to remove.
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

/// The busy contract across threads (`rupa_conformance::busy_sync`): a
/// stream waits for the statements that passed their busy check, one of
/// them held at a lock inside SQLite, and later statements fail at once.
#[test]
fn a_stream_waits_for_the_statements_that_passed_their_check() {
    let db = TempDb(std::env::temp_dir().join(format!("rupa-rows-busy-{}.db", std::process::id())));
    let attach = format!("ATTACH DATABASE '{}' AS conformance", db.0.display());

    db.remove();

    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection().execute_batch(&attach).expect("attach");
    exec.connection().execute_batch(SQLITE_DDL).expect("schema");
    exec.connection()
        .busy_handler(Some(waiting))
        .expect("busy handler");

    let holder = Connection::open(&db.0).expect("open the holder");

    rupa_conformance::busy_sync(&exec, exec.gate(), &Locked(Mutex::new(holder)), |e| {
        matches!(e, SqliteError::Tx(TxError::Busy))
    });
}

/// A large result dropped after its first row: the statement is reset, so
/// the connection is clean and the next statement reads its own result.
#[test]
fn a_large_result_dropped_after_one_row_leaves_the_connection_clean() {
    let exec = executor();

    {
        let mut open = many().execute(&exec);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    assert!(!exec.is_dirty());
    assert_eq!(many().execute(&exec).count(), MANY as usize);

    let tx = exec.begin().expect("begin");

    {
        let mut open = many().execute(&tx);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    add(&tx, 1);
    tx.commit().expect("commit after the dropped stream");
    assert_eq!(every_note().execute(&exec).count(), 1);
}

/// Dropping a stream ends its read: in shared-cache mode another
/// connection's write to the table is refused while the stream reads it,
/// and goes through once the stream is dropped.
#[test]
fn a_dropped_stream_ends_its_read() {
    let url = "file:rupa_rows_dropped_stream?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let writer = Connection::open_with_flags(url, flags).expect("open the writer");
    let exec =
        SqliteExecutor::new(Connection::open_with_flags(url, flags).expect("open")).expect("wrap");
    let stream = || {
        raw()
            .sql("SELECT n FROM numbers ORDER BY n")
            .rows::<Vec<Count>>()
            .streamed()
    };
    let write = || writer.execute("INSERT INTO numbers VALUES (3)", []);

    writer
        .execute_batch("CREATE TABLE numbers (n INTEGER); INSERT INTO numbers VALUES (1), (2);")
        .expect("schema");

    {
        let mut open = stream().execute(&exec);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
        assert!(write().is_err(), "the open stream still reads the table");
    }

    write().expect("the dropped stream's read is over");
    assert_eq!(stream().execute(&exec).count(), 3);
}

/// A checked-out connection and a pool's owned transaction stream on their
/// connection.
#[test]
fn pooled_connections_stream() {
    let manager = SqliteManager::new(SqliteTarget::Memory).on_connect(|conn| {
        conn.execute_batch(SQLITE_ATTACH)?;
        conn.execute_batch(SQLITE_DDL)
    });
    let pool = SqlitePool::new(manager, &PoolConfig::default()).expect("pool");

    {
        let conn = pool.get().expect("checkout");

        add(&conn, 2);
        assert_eq!(every_note().execute(&conn).count(), 2);
    }

    let tx = pool.begin().expect("begin");

    add(&tx, 1);
    assert_eq!(every_note().execute(&tx).count(), 3);
    tx.commit().expect("commit");
}

/// Five rows, the third of which SQLite fails to compute (`json('{')` is
/// malformed): the failure happens while the statement is stepped.
const FAILS_ON_THE_THIRD_ROW: &str = "WITH RECURSIVE c(n) AS \
     (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5) \
     SELECT n, json(CASE WHEN n = 3 THEN '{' ELSE '1' END) FROM c";

/// A row SQLite fails to compute mid-stream is the stream's last item, as
/// the driver's own error: the variant and code the buffered path returns.
#[test]
fn a_failure_mid_stream_is_the_drivers_error() {
    let exec = executor();
    let query = || raw().sql(FAILS_ON_THE_THIRD_ROW).rows::<Vec<Count>>();
    let items: Vec<_> = query().streamed().execute(&exec).collect();
    let buffered = query()
        .execute(&exec)
        .expect_err("the buffered read fails too");

    assert_eq!(items.len(), 3, "two rows, then the error: {items:?}");
    assert!(matches!(items[..2], [Ok(Count(1)), Ok(Count(2))]));

    let Some(Err(SqliteError::Db(rusqlite::Error::SqliteFailure(streamed, _)))) = items.last()
    else {
        panic!("expected SQLite's own failure, got {items:?}");
    };
    let SqliteError::Db(rusqlite::Error::SqliteFailure(expected, _)) = buffered else {
        panic!("expected SQLite's own failure, got {buffered:?}");
    };

    assert_eq!(streamed.extended_code, expected.extended_code);
    assert_eq!(streamed.code, rusqlite::ErrorCode::Unknown, "SQLITE_ERROR");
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

/// A streamed row whose column cannot be read as the field's type fails
/// with a structured `RowError` naming the column, the type and the
/// storage class, not the value.
#[test]
fn a_column_read_failure_is_a_structured_row_error() {
    let exec = executor();
    let read = |sql: &'static str| -> SqliteError {
        let mut items = raw()
            .sql(sql)
            .rows::<Vec<Small>>()
            .streamed()
            .execute(&exec);

        items.next().expect("an item").expect_err("refused")
    };

    let fits = raw()
        .sql("SELECT 5")
        .rows::<Vec<Small>>()
        .streamed()
        .execute(&exec)
        .next();
    let text = read("SELECT 'not a number'");
    let large = read("SELECT 70000");

    assert!(matches!(fits, Some(Ok(Small(5)))), "{fits:?}");
    assert!(
        matches!(
            &text,
            SqliteError::Result(ResultError::Row(RowError::Mismatch {
                index: 0,
                want: SqlType::I16,
                found,
            })) if found == "TEXT"
        ),
        "{text:?}"
    );
    assert!(
        matches!(
            large,
            SqliteError::Result(ResultError::Row(RowError::OutOfRange {
                index: 0,
                want: SqlType::I16,
                value: 70_000,
            }))
        ),
        "{large:?}"
    );
}
