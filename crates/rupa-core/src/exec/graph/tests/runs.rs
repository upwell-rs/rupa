//! What a write sends when it runs to its end or fails, the same in both
//! modes.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::writes::{insert_order, update_order};
use super::*;
use crate::asynchronous::{SingleConnection, Transaction as _};
use crate::connection::{DynConnection, complete_write_dyn, complete_write_dyn_awaited};
use crate::error::DatabaseError;
use crate::pool::{PoolStatus, Pooled};
use crate::sync::Transaction as _;

/// Where a write is executed.
#[derive(Debug, Clone, Copy)]
pub(super) enum On {
    /// The connection itself.
    Connection,
    /// An open transaction on it.
    Transaction,
}

/// Executes `write` on `conn` in both modes, `on` the connection or an open
/// transaction, which commits afterwards, and once more in both behind a
/// `dyn` connection. All must send the same; the sync result, and what was
/// sent.
pub(super) fn execute<R: Send>(
    conn: impl Fn() -> Conn,
    on: On,
    write: impl Fn() -> Write<R>,
) -> (Result<R, Fake>, Vec<String>) {
    let blocking = conn();
    let awaited = Held::new(conn(), None);

    let (result, other) = match on {
        On::Connection => (write().execute(&blocking), now(write().execute(&awaited))),
        On::Transaction => {
            let tx = sync::Transactional::begin(&blocking).expect("begins");
            let result = write().execute(&tx);

            tx.commit().expect("the transaction is usable");

            let tx = now(asynchronous::Transactional::begin(&awaited)).expect("begins");
            let other = now(write().execute(&tx));

            now(tx.commit()).expect("the transaction is usable");

            (result, other)
        }
    };

    assert_eq!(result.is_ok(), other.is_ok(), "both modes agree");
    assert_eq!(blocking.sent(), awaited.conn.sent(), "both modes agree");

    let erased = execute_dyn(conn, on, write);

    assert_eq!(result.is_ok(), erased.0, "a `dyn` connection agrees");
    assert_eq!(blocking.sent(), erased.1, "a `dyn` connection agrees");

    (result, blocking.sent())
}

/// [`execute`] behind a `dyn` connection, whether it succeeded only.
fn execute_dyn<R: Send>(
    conn: impl Fn() -> Conn,
    on: On,
    write: impl Fn() -> Write<R>,
) -> (bool, Vec<String>) {
    let blocking = conn();
    let awaited = Held::new(conn(), None);
    let run = |conn: &dyn DynConnection<Immediate>| complete_write_dyn(conn, write()).is_ok();
    let wait =
        |conn: &dyn DynConnection<Awaited>| now(complete_write_dyn_awaited(conn, write())).is_ok();

    let (done, other) = match on {
        On::Connection => (run(&blocking), wait(&awaited)),
        On::Transaction => {
            let tx = sync::Transactional::begin(&blocking).expect("begins");
            let done = run(&tx);

            tx.commit().expect("the transaction is usable");

            let tx = now(asynchronous::Transactional::begin(&awaited)).expect("begins");
            let other = wait(&tx);

            now(tx.commit()).expect("the transaction is usable");

            (done, other)
        }
    };

    assert_eq!(done, other, "both modes agree");
    assert_eq!(blocking.sent(), awaited.conn.sent(), "both modes agree");

    (done, blocking.sent())
}

pub(super) fn sqlite() -> Conn {
    Conn::new(DialectId::Sqlite)
}

fn mysql() -> Conn {
    Conn::new(DialectId::MySql)
}

/// A write of two statements whose result can't be read.
fn unreadable() -> Write<i64> {
    Write::new(insert_order(1).graph, |_| Err(ResultError::ShapeMismatch))
}

/// Whether `result` is the write error of a row of `table` that was not found.
pub(super) fn is_not_found<R>(result: &Result<R, Fake>, table: &str) -> bool {
    matches!(
        result,
        Err(Fake::Result(ResultError::Write(WriteError::NotFound { table: missing })))
            if missing.to_string() == table
    )
}

#[test]
fn several_statements_run_in_one_transaction() {
    let (id, sent) = execute(sqlite, On::Connection, || insert_order(2));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(
        sent,
        [
            "BEGIN",
            "INSERT orders",
            "INSERT lines",
            "INSERT lines",
            "COMMIT"
        ]
    );
}

#[test]
fn an_open_transaction_gets_a_savepoint() {
    let (id, sent) = execute(sqlite, On::Transaction, || insert_order(1));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(
        sent,
        [
            "BEGIN",
            "SAVEPOINT 1",
            "INSERT orders",
            "INSERT lines",
            "RELEASE 1",
            "COMMIT"
        ]
    );
}

#[test]
fn one_statement_runs_without_a_transaction() {
    let (id, sent) = execute(sqlite, On::Connection, || insert_order(0));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(sent, ["INSERT orders"]);

    let (updated, sent) = execute(mysql, On::Transaction, || update_order(Some(7)));

    updated.expect("updates");
    assert_eq!(sent, ["BEGIN", "UPDATE orders", "COMMIT"], "no savepoint");
}

#[test]
fn an_insert_of_one_statement_is_not_rolled_back_when_its_key_is_null() {
    let null = || sqlite().with("INSERT orders", Odd::Null);

    let (result, sent) = execute(null, On::Connection, || insert_order(0));

    assert!(
        matches!(
            result,
            Err(Fake::Result(ResultError::Write(
                WriteError::KeyNotReturned { .. }
            )))
        ),
        "{result:?}"
    );
    assert_eq!(sent, ["INSERT orders"]);
}

#[test]
fn an_update_of_one_statement_is_not_rolled_back_when_it_changed_several_rows() {
    let twice = || sqlite().with("UPDATE orders", Odd::TwoRows);

    let (result, sent) = execute(twice, On::Connection, || update_order(Some(7)));

    assert!(
        matches!(result, Err(Fake::Result(ResultError::TooManyRows))),
        "{result:?}"
    );
    assert_eq!(sent, ["UPDATE orders"]);
}

#[test]
fn mysql_reads_the_key_back_in_the_same_transaction() {
    let (id, sent) = execute(mysql, On::Connection, || insert_order(0));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn a_failed_write_is_rolled_back() {
    let missed = || sqlite().with("INSERT lines", Odd::NoRow);
    let (result, sent) = execute(missed, On::Connection, || insert_order(2));

    assert!(is_not_found(&result, "lines"), "{result:?}");
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "ROLLBACK"]);

    let failed = || sqlite().with("INSERT lines", Odd::Fails);
    let (result, sent) = execute(failed, On::Connection, || insert_order(2));

    assert!(matches!(result, Err(Fake::Tx(TxError::Busy))), "{result:?}");
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "ROLLBACK"]);
}

#[test]
fn a_failed_write_leaves_the_open_transaction_usable() {
    let failed = || sqlite().with("INSERT lines", Odd::Fails);
    let (result, sent) = execute(failed, On::Transaction, || insert_order(1));

    assert!(matches!(result, Err(Fake::Tx(TxError::Busy))), "{result:?}");
    assert_eq!(
        sent,
        [
            "BEGIN",
            "SAVEPOINT 1",
            "INSERT orders",
            "INSERT lines",
            "ROLLBACK TO 1",
            "COMMIT"
        ]
    );
}

#[test]
fn a_result_that_cannot_be_read_is_rolled_back() {
    let (result, sent) = execute(sqlite, On::Connection, unreadable);

    assert!(
        matches!(result, Err(Fake::Result(ResultError::ShapeMismatch))),
        "{result:?}"
    );
    assert_eq!(sent.last().map(String::as_str), Some("ROLLBACK"));
}

/// Executes `write` in both modes on connections that refuse the control
/// statement `refused`. Only a sync transaction tries its rollback again
/// when it is dropped; an async one must leave it owed.
fn refusing<R: Send>(refused: &'static str, write: impl Fn() -> Write<R>) -> [Result<R, Fake>; 2] {
    let conn = || sqlite().with(refused, Odd::Fails);
    let awaited = Held::new(conn(), None);
    let results = [write().execute(&conn()), now(write().execute(&awaited))];

    assert!(awaited.is_dirty(), "the rollback is owed");
    assert!(!awaited.is_poisoned(), "the database answered");

    results
}

#[test]
fn the_error_of_the_write_wins_over_its_rollbacks() {
    for result in refusing("ROLLBACK", unreadable) {
        assert!(
            matches!(result, Err(Fake::Result(ResultError::ShapeMismatch))),
            "{result:?}"
        );
    }
}

#[test]
fn a_commit_that_fails_fails_the_write() {
    for result in refusing("COMMIT", || insert_order(1)) {
        assert!(matches!(result, Err(Fake::Tx(TxError::Busy))), "{result:?}");
    }
}

#[test]
fn a_model_that_cannot_be_written_sends_nothing() {
    let (result, sent) = execute(sqlite, On::Connection, || update_order(None));

    assert!(
        matches!(
            result,
            Err(Fake::Result(ResultError::Write(WriteError::NoKey { table })))
                if table == Orders::TABLE
        ),
        "{result:?}"
    );
    assert!(sent.is_empty(), "{sent:?}");
}

/// A pool of one shared [`Conn`] that counts its checkouts.
#[derive(Debug)]
struct Shared {
    dialect: DynDialect,
    conn: Arc<Conn>,
    gets: AtomicUsize,
}

impl sync::Pool for Shared {
    type Conn = Pooled<Arc<Conn>>;

    fn get(&self) -> Result<Pooled<Arc<Conn>>, Fake> {
        self.gets.fetch_add(1, Ordering::Relaxed);

        Ok(Pooled::new(Arc::clone(&self.conn)))
    }

    fn status(&self) -> PoolStatus {
        PoolStatus::default()
    }
}

crate::pool_executor!(sync, [] Shared, |pool| &pool.dialect);

#[test]
fn a_pool_checks_out_one_connection_for_the_whole_write() {
    let pool = Shared {
        dialect: DynDialect::new(DialectId::MySql),
        conn: Arc::new(mysql()),
        gets: AtomicUsize::new(0),
    };

    assert!(update_order(None).execute(&pool).is_err());
    assert_eq!(pool.gets.load(Ordering::Relaxed), 0, "nothing to send");

    assert_eq!(insert_order(1).execute(&pool).expect("inserts"), 7);
    assert_eq!(pool.gets.load(Ordering::Relaxed), 1);

    let erased = complete_write_dyn(&pool, insert_order(1)).expect("inserts");
    let awaited = now(complete_write_dyn_awaited(&pool, insert_order(1))).expect("inserts");

    assert_eq!((erased, awaited), (7, 7));
    assert_eq!(pool.gets.load(Ordering::Relaxed), 3, "one for each write");
}

#[test]
fn an_async_pool_runs_a_write_behind_a_dyn_connection() {
    let pool = SingleConnection::new(Held::new(sqlite(), None));

    let id = now(complete_write_dyn_awaited(&pool, insert_order(1)));
    let conn = now(asynchronous::Pool::get(&pool)).expect("the write gave it back");

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(
        conn.conn.sent(),
        ["BEGIN", "INSERT orders", "INSERT lines", "COMMIT"]
    );
}

#[test]
fn a_dyn_connection_keeps_the_error_of_the_write() {
    let missed = sqlite().with("UPDATE orders", Odd::NoRow);
    let error: DatabaseError =
        complete_write_dyn(&missed, update_order(Some(7))).expect_err("no such order");

    assert!(
        matches!(
            error.result_error(),
            Some(ResultError::Write(WriteError::NotFound { .. }))
        ),
        "{error:?}"
    );
}

#[test]
fn an_erased_executor_runs_a_write() {
    let conn = Arc::new(Held::new(sqlite(), None));
    let erased = BoxExecutor::new(Arc::clone(&conn));

    assert_eq!(now(insert_order(1).execute(&erased)).expect("inserts"), 7);
    assert_eq!(
        conn.conn.sent(),
        ["BEGIN", "INSERT orders", "INSERT lines", "COMMIT"]
    );
}
