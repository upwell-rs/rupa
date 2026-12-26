//! Async transactions on a fake connection whose transaction-control
//! statements can be held in flight: sent on their first poll, never
//! answered while held.

use super::*;
use crate::lock::{LockNamespace, LockState};
use crate::tx::test_support::Fake;
use crate::tx::test_support::asynchronous::{HeldConn, now, poll_once_and_drop};

/// Asserts `conn` is poisoned: it refuses statements, `clean` and new
/// transactions, and a pool would discard it rather than keep it idle.
fn assert_poisoned(conn: &HeldConn) {
    let probe = LockState::release(LockKey::new(LockNamespace::new("probe"), 1));

    assert!(conn.is_dirty(), "a pool must not reuse it as it is");
    assert!(conn.owes_lock_release(), "a pool discards it");
    assert!(
        matches!(now(conn.clean()), Err(Fake::Tx(TxError::Poisoned))),
        "it cannot be cleaned"
    );
    assert!(
        matches!(
            now(conn.execute(&probe, Expect::Affected)),
            Err(Fake::Tx(TxError::Poisoned))
        ),
        "it refuses statements"
    );
    assert!(
        matches!(now(conn.begin()), Err(Fake::Tx(TxError::Poisoned))),
        "it refuses a new transaction"
    );
}

#[test]
fn a_begin_cancelled_in_flight_poisons_the_connection() {
    let conn = HeldConn::new();

    conn.hold(true);

    assert!(poll_once_and_drop(conn.begin()), "BEGIN is in flight");

    conn.hold(false);

    assert_eq!(conn.sent(), [TxStatement::Begin(TxOptions::default())]);
    assert!(!conn.slot().is_open(), "no transaction is tracked");
    assert_poisoned(&conn);
    assert_eq!(
        conn.sent(),
        [TxStatement::Begin(TxOptions::default())],
        "nothing is sent on a guess afterwards"
    );
}

#[test]
fn a_savepoint_cancelled_in_flight_poisons_the_connection() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");

    conn.hold(true);

    assert!(poll_once_and_drop(tx.begin()), "SAVEPOINT is in flight");

    conn.hold(false);
    drop(tx);

    assert!(
        !conn.slot().is_open(),
        "the dropped transaction freed its slot"
    );
    assert_poisoned(&conn);
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
        ],
        "neither `ROLLBACK TO` an unknown savepoint nor the owed `ROLLBACK` is sent"
    );
}

/// Cancels ending `tx` in flight: `true` if it was.
fn cancel_finish(tx: Tx<&HeldConn>, finish: Finish) -> bool {
    match finish {
        Finish::Commit => poll_once_and_drop(tx.commit()),
        Finish::Rollback => poll_once_and_drop(tx.rollback()),
    }
}

#[test]
fn a_finish_cancelled_in_flight_poisons_the_connection() {
    let finishes = [
        ("commit", Finish::Commit, TxStatement::Commit),
        ("rollback", Finish::Rollback, TxStatement::Rollback),
    ];

    for (name, finish, statement) in finishes {
        let conn = HeldConn::new();
        let tx = now(conn.begin()).expect("begun");

        conn.hold(true);

        assert!(cancel_finish(tx, finish), "{name}: in flight");

        conn.hold(false);

        assert!(!conn.slot().is_open(), "{name}: the slot is freed");
        assert_poisoned(&conn);
        assert_eq!(
            conn.sent(),
            [TxStatement::Begin(TxOptions::default()), statement],
            "{name}: never retried, and no rollback sent on a guess"
        );
    }
}

#[test]
fn a_savepoint_finish_cancelled_in_flight_poisons_the_connection() {
    let finishes = [
        ("release", Finish::Commit, TxStatement::ReleaseSavepoint(1)),
        (
            "rollback to",
            Finish::Rollback,
            TxStatement::RollbackToSavepoint(1),
        ),
    ];

    for (name, finish, statement) in finishes {
        let conn = HeldConn::new();
        let tx = now(conn.begin()).expect("begun");
        let savepoint = now(tx.begin()).expect("a savepoint");

        conn.hold(true);

        assert!(cancel_finish(savepoint, finish), "{name}: in flight");

        conn.hold(false);
        drop(tx);

        assert_poisoned(&conn);
        assert_eq!(
            conn.sent().last(),
            Some(&statement),
            "{name}: nothing is sent after it"
        );
    }
}

#[test]
fn a_begin_dropped_before_its_first_poll_sends_nothing() {
    let conn = HeldConn::new();

    drop(conn.begin());

    assert!(conn.sent().is_empty());
    assert!(!conn.is_dirty(), "nothing was sent, so nothing is unknown");
}

#[test]
fn transactions_that_finish_leave_the_connection_usable() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");
    let savepoint = now(tx.begin()).expect("a savepoint");

    now(savepoint.commit()).expect("released");
    now(tx.commit()).expect("committed");

    assert!(!conn.is_dirty());

    drop(now(conn.begin()).expect("begun again"));

    assert!(
        !conn.is_poisoned(),
        "a dropped transaction only owes its rollback"
    );
    assert!(!conn.owes_lock_release(), "a pool keeps the connection");

    now(conn.clean()).expect("the owed rollback is sent");

    assert!(!conn.is_dirty());
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
            TxStatement::ReleaseSavepoint(1),
            TxStatement::Commit,
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Rollback,
        ]
    );
}

#[test]
fn a_begin_refused_before_it_is_sent_does_not_poison() {
    let conn = HeldConn::new();
    let first = now(conn.begin()).expect("begun");

    assert!(
        matches!(now(conn.begin()), Err(Fake::Tx(TxError::AlreadyOpen))),
        "one transaction per connection"
    );

    drop(first);

    assert!(!conn.is_poisoned(), "a refused BEGIN has a known outcome");
}

#[test]
fn statements_and_explicit_rollbacks_go_through_savepoints() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");
    let savepoint = now(tx.begin()).expect("a savepoint");
    let probe = LockState::release(LockKey::new(LockNamespace::new("probe"), 1));

    let outcome = now(savepoint.execute(&probe, Expect::Affected));

    now(savepoint.rollback()).expect("rolled back to the savepoint");
    now(tx.rollback()).expect("rolled back");

    assert!(matches!(outcome, Ok(Outcome::Affected(1))));
    assert!(!conn.is_dirty());
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
            TxStatement::RollbackToSavepoint(1),
            TxStatement::Rollback,
        ]
    );
}

// With a feature that listens, the guard keeps what it reports.
#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
#[test]
fn a_transaction_does_not_grow_while_nothing_listens() {
    let unobserved = size_of::<(&HeldConn, u32, bool)>();

    assert_eq!(size_of::<Tx<&HeldConn>>(), unobserved);
}
