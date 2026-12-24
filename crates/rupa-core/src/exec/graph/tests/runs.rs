//! What a write sends when it runs to its end or fails, the same in both
//! modes.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::asynchronous::Transaction as _;
use crate::pool::{PoolStatus, Pooled};
use crate::sync::Transaction as _;

/// Executes `write` on `conn` in both modes, inside an open transaction if
/// `nested`, which commits afterwards. Both must send the same; the sync
/// result, and what was sent.
fn execute<R: Send>(
    conn: impl Fn() -> Conn,
    nested: bool,
    write: impl Fn() -> Write<R>,
) -> (Result<R, Fake>, Vec<String>) {
    let blocking = conn();
    let awaited = Held::new(conn(), None);

    let (result, other) = match nested {
        false => (write().execute(&blocking), now(write().execute(&awaited))),
        true => {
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

    (result, blocking.sent())
}

fn sqlite() -> Conn {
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
fn is_not_found<R>(result: &Result<R, Fake>, table: &str) -> bool {
    matches!(
        result,
        Err(Fake::Result(ResultError::Write(WriteError::NotFound { table: missing })))
            if missing.to_string() == table
    )
}

#[test]
fn several_statements_run_in_one_transaction() {
    let (id, sent) = execute(sqlite, false, || insert_order(2));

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
    let (id, sent) = execute(sqlite, true, || insert_order(1));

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
    let (id, sent) = execute(sqlite, false, || insert_order(0));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(sent, ["INSERT orders"]);

    let (updated, sent) = execute(mysql, true, || update_order(Some(7)));

    updated.expect("updates");
    assert_eq!(sent, ["BEGIN", "UPDATE orders", "COMMIT"], "no savepoint");
}

#[test]
fn mysql_reads_the_key_back_in_the_same_transaction() {
    let (id, sent) = execute(mysql, false, || insert_order(0));

    assert_eq!(id.expect("inserts"), 7);
    assert_eq!(sent, ["BEGIN", "INSERT orders", "SELECT", "COMMIT"]);
}

#[test]
fn a_failed_write_is_rolled_back() {
    let missed = || sqlite().with("INSERT lines", Odd::NoRow);
    let (result, sent) = execute(missed, false, || insert_order(2));

    assert!(is_not_found(&result, "lines"), "{result:?}");
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "ROLLBACK"]);

    let failed = || sqlite().with("INSERT lines", Odd::Fails);
    let (result, sent) = execute(failed, false, || insert_order(2));

    assert!(matches!(result, Err(Fake::Tx(TxError::Busy))), "{result:?}");
    assert_eq!(sent, ["BEGIN", "INSERT orders", "INSERT lines", "ROLLBACK"]);
}

#[test]
fn a_failed_write_leaves_the_open_transaction_usable() {
    let failed = || sqlite().with("INSERT lines", Odd::Fails);
    let (result, sent) = execute(failed, true, || insert_order(1));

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
    let (result, sent) = execute(sqlite, false, unreadable);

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
    let (result, sent) = execute(sqlite, false, || update_order(None));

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
