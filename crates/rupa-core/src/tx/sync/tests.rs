//! Sync transactions on a connection that can refuse to open or end them.

use super::*;
use crate::raw;
use crate::tx::test_support::Fake;
use crate::tx::test_support::sync::{Conn, Sent};

/// Sends one statement through `executor`, by `execute` and by `run`.
fn send(executor: &impl Executor<Error = Fake>) {
    let query = raw().sql("DELETE FROM users").affected();

    let executed = executor.execute(query.statement(), query.expect());
    let ran = executor.run(query);

    assert!(matches!(executed, Ok(Outcome::Affected(1))));
    assert!(matches!(ran, Ok(1)));
}

fn begun() -> Sent {
    Sent::Control(TxStatement::Begin(TxOptions::default()))
}

#[test]
fn statements_run_on_the_connection_through_a_transaction_and_its_savepoint() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");
    let savepoint = tx.begin().expect("a savepoint");

    send(&savepoint);
    savepoint.commit().expect("released");
    send(&tx);
    tx.commit().expect("committed");

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Statement,
            Sent::Statement,
            Sent::Control(TxStatement::ReleaseSavepoint(1)),
            Sent::Statement,
            Sent::Statement,
            Sent::Control(TxStatement::Commit),
        ]
    );
}

#[test]
fn an_explicit_rollback_is_sent_once() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    tx.begin()
        .expect("a savepoint")
        .rollback()
        .expect("rolled back to it");
    tx.rollback().expect("rolled back");

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Control(TxStatement::RollbackToSavepoint(1)),
            Sent::Control(TxStatement::Rollback),
        ]
    );
}

#[test]
fn a_dropped_transaction_is_rolled_back_at_once() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    drop(tx.begin().expect("a savepoint"));
    drop(tx);

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Control(TxStatement::RollbackToSavepoint(1)),
            Sent::Control(TxStatement::Rollback),
        ]
    );
    assert!(!conn.slot().is_open());
}

#[test]
fn a_refused_commit_leaves_the_rollback_deferred() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    conn.refuse();

    assert!(matches!(tx.commit(), Err(Fake::Refused)));
    assert_eq!(conn.take_sent(), [begun(), Sent::Deferred(0)]);
    assert!(!conn.slot().is_open());
}

#[test]
fn a_refused_begin_opens_no_transaction() {
    let conn = Conn::default();

    conn.refuse();

    assert!(matches!(conn.begin(), Err(Fake::Refused)));
    assert!(conn.take_sent().is_empty());
    assert!(!conn.slot().is_open());
}

// With a feature that listens, the guard keeps what it reports.
#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
#[test]
fn a_transaction_does_not_grow_while_nothing_listens() {
    let unobserved = size_of::<(&Conn, u32, bool)>();

    assert_eq!(size_of::<Tx<&Conn>>(), unobserved);
}
