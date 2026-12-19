//! `PRAGMA foreign_keys`: references are enforced on every connection,
//! unless turned off.

mod common;

use common::Count;
use rupa::core::exec::ExecError as _;
use rupa::sync::{Pool, Transactional, TxConnection};
use rupa::{ConstraintKind, ErrorKind, Execute as _, PoolConfig, raw};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};
use rusqlite::Connection;

const SCHEMA: &str = "CREATE TABLE authors (id INTEGER PRIMARY KEY); \
     CREATE TABLE books (author_id INTEGER NOT NULL REFERENCES authors (id));";

/// A connection with enforcement set explicitly, whatever default SQLite was
/// compiled with.
fn connection(foreign_keys: bool) -> Connection {
    let conn = Connection::open_in_memory().expect("open");
    conn.pragma_update(None, "foreign_keys", foreign_keys)
        .expect("set foreign keys");

    conn
}

/// Creates the tables and inserts a book whose author doesn't exist.
fn insert_orphan(exec: &mut SqliteExecutor) -> Result<u64, SqliteError> {
    exec.connection()
        .execute_batch(SCHEMA)
        .expect("create tables");

    raw()
        .sql("INSERT INTO books (author_id) VALUES (1)")
        .affected()
        .execute(&*exec)
}

fn assert_refused(result: Result<u64, SqliteError>) {
    let error = result.expect_err("the author doesn't exist");

    assert_eq!(
        error.kind(),
        ErrorKind::Constraint(ConstraintKind::ForeignKey)
    );
}

#[test]
fn an_in_memory_executor_enforces_references() {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    assert_refused(insert_orphan(&mut exec));
}

#[test]
fn wrapping_a_connection_turns_enforcement_on() {
    let mut exec = SqliteExecutor::new(connection(false)).expect("wrap");

    assert_refused(insert_orphan(&mut exec));
}

#[test]
fn enforcement_can_be_turned_off_and_on() {
    let off = SqliteExecutor::open_in_memory().expect("open");
    let wrapped = SqliteExecutor::new(connection(false)).expect("wrap");
    let mut off = off.foreign_keys(false).expect("turn off");
    let mut on = wrapped
        .foreign_keys(false)
        .expect("turn off")
        .foreign_keys(true)
        .expect("turn on again");

    assert_eq!(insert_orphan(&mut off).expect("not enforced"), 1);
    assert_refused(insert_orphan(&mut on));
}

#[test]
fn a_transaction_left_open_blocks_the_change() {
    let conn = connection(false);

    conn.execute_batch("BEGIN").expect("begin");

    let error = SqliteExecutor::new(conn).expect_err("the pragma is ignored in a transaction");

    assert!(matches!(error, SqliteError::ForeignKeys(_)), "{error}");
}

#[test]
fn a_transaction_left_open_is_fine_when_enforcement_is_already_on() {
    let conn = connection(true);

    conn.execute_batch("BEGIN").expect("begin");

    SqliteExecutor::new(conn).expect("nothing to change");
}

#[test]
fn a_rollback_owed_by_a_dropped_transaction_is_sent_first() {
    let exec = SqliteExecutor::open_in_memory().expect("open");
    let tx = exec.begin().expect("begin");
    let mut stream = raw()
        .sql("SELECT 1 UNION ALL SELECT 2")
        .rows::<Vec<Count>>()
        .streamed()
        .execute(&exec);

    assert_eq!(stream.next().expect("a row").expect("it reads"), Count(1));
    drop(tx);
    drop(stream);

    assert!(exec.is_dirty(), "the rollback is still owed");

    let mut exec = exec.foreign_keys(false).expect("the rollback goes first");

    assert_eq!(insert_orphan(&mut exec).expect("not enforced"), 1);
}

#[test]
fn a_pool_keeps_its_own_setting() {
    let manager = || SqliteManager::new(SqliteTarget::Memory);
    let orphan = |manager| {
        let pool = SqlitePool::new(manager, &PoolConfig::default()).expect("pool");
        let mut conn = pool.get().expect("connection");

        insert_orphan(&mut conn)
    };

    assert_refused(orphan(manager()));
    assert_eq!(
        orphan(manager().foreign_keys(false)).expect("not enforced"),
        1
    );
    assert_eq!(
        orphan(manager().on_connect(|conn| conn.pragma_update(None, "foreign_keys", false)))
            .expect("the hook has the last word"),
        1
    );
}
