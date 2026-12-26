//! What a write leaves behind when its future is dropped midway.

use std::future::Future;
use std::pin::pin;

use super::writes::{insert_order, update_order};
use super::*;
use crate::arity::One;
use crate::connection::complete_write_dyn_awaited;

/// A connection that never answers the statement `holds`.
fn held(holds: &'static str) -> Held {
    Held::new(Conn::new(DialectId::Sqlite), Some(holds))
}

/// Polls `future` once and drops it; it must be waiting.
fn cancel(future: impl Future) {
    let polled = pin!(future).poll(&mut Context::from_waker(Waker::noop()));

    assert!(polled.is_pending(), "a statement is in flight");
}

#[test]
fn a_write_cancelled_as_its_transaction_begins_or_ends_poisons_the_connection() {
    for control in ["BEGIN", "COMMIT"] {
        let conn = held(control);

        cancel(insert_order(1).execute(&conn));
        conn.release();

        assert!(conn.is_poisoned(), "{control}");
        assert_eq!(conn.conn.sent().last().map(String::as_str), Some(control));
        assert!(
            matches!(
                now(insert_order(0).execute(&conn)),
                Err(Fake::Tx(TxError::Poisoned))
            ),
            "{control}: the connection is refused"
        );
    }
}

#[test]
fn a_write_cancelled_as_it_rolls_back_poisons_the_connection() {
    let conn = Conn::new(DialectId::Sqlite).with("INSERT lines", Odd::NoRow);
    let conn = Held::new(conn, Some("ROLLBACK"));

    cancel(insert_order(1).execute(&conn));

    assert!(conn.is_poisoned());
}

#[test]
fn a_write_cancelled_at_a_statement_is_rolled_back_before_the_next_one() {
    let conn = held("INSERT lines");

    cancel(insert_order(1).execute(&conn));
    conn.release();

    assert!(!conn.is_poisoned(), "the transaction's state is known");
    assert!(conn.is_dirty(), "the rollback is owed");

    now(update_order(Some(7)).execute(&conn)).expect("the connection is usable");

    assert_eq!(
        conn.conn.sent(),
        [
            "BEGIN",
            "INSERT orders",
            "INSERT lines",
            "ROLLBACK",
            "UPDATE orders"
        ]
    );
}

#[test]
fn a_write_cancelled_behind_a_dyn_connection_owes_its_rollback() {
    for statement in ["INSERT lines", "SELECT"] {
        let conn = held(statement);
        let write = insert_order(1).reading_back::<Order, One>();

        cancel(complete_write_dyn_awaited(&conn, write));
        conn.release();

        assert!(!conn.is_poisoned(), "{statement}: the state is known");
        assert!(conn.is_dirty(), "{statement}: the rollback is owed");
    }
}

#[test]
fn a_write_cancelled_in_a_savepoint_leaves_the_transaction_usable() {
    let conn = held("INSERT lines");
    let tx = now(asynchronous::Tx::begin(&conn, TxOptions::default())).expect("begins");

    cancel(insert_order(1).execute(&tx));
    conn.release();

    now(asynchronous::Transaction::commit(tx)).expect("the transaction is usable");

    assert_eq!(
        conn.conn.sent(),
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
fn a_write_dropped_before_its_first_poll_sends_nothing() {
    let conn = held("BEGIN");

    drop(insert_order(1).execute(&conn));

    assert!(conn.conn.sent().is_empty());
    assert!(!conn.is_poisoned());
}
