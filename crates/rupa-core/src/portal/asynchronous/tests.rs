//! What a cursor's read-only snapshot leaves on its connection, whichever
//! way it ends.

use super::*;
use crate::tx::test_support::Fake;
use crate::tx::test_support::asynchronous::{HeldConn, now};

/// A snapshot on `conn` whose `BEGIN` was answered.
fn open(conn: &HeldConn) -> Snapshot<'_, HeldConn> {
    let mut snapshot = Snapshot::claim(conn)
        .expect("the slot is free")
        .expect("no transaction is open");
    let begin = snapshot.begin();

    snapshot.answered(&now(conn.control(begin)));

    assert!(snapshot.is_open());

    snapshot
}

#[test]
fn a_committed_snapshot_owes_nothing() {
    let conn = HeldConn::new();
    let mut snapshot = open(&conn);
    let commit = snapshot.commit();

    snapshot.answered(&now(conn.control(commit)));
    drop(snapshot);

    assert!(!conn.is_dirty());
    assert!(!conn.slot().is_open());
}

#[test]
fn a_snapshot_dropped_open_owes_its_rollback() {
    let conn = HeldConn::new();

    drop(open(&conn));

    assert!(conn.is_dirty());
    assert!(!conn.is_poisoned());

    now(conn.clean()).expect("the owed rollback is sent");

    assert_eq!(conn.sent().last(), Some(&TxStatement::Rollback));
}

#[test]
fn a_snapshot_dropped_while_it_is_answered_poisons_the_connection() {
    let beginning = HeldConn::new();
    let committing = HeldConn::new();
    let mut claimed = Snapshot::claim(&beginning)
        .expect("the slot is free")
        .expect("no transaction is open");
    let mut opened = open(&committing);

    claimed.begin();
    opened.commit();
    drop((claimed, opened));

    assert!(beginning.is_poisoned());
    assert!(committing.is_poisoned());
}

#[test]
fn a_failed_commit_leaves_the_snapshot_to_roll_back() {
    let conn = HeldConn::new();
    let mut snapshot = open(&conn);

    snapshot.commit();
    snapshot.answered(&Err::<(), _>(Fake::Refused));

    assert!(snapshot.is_open());

    drop(snapshot);

    assert!(conn.is_dirty());
    assert!(!conn.is_poisoned());
}

// With a feature that listens, the guard keeps what it reports.
#[cfg(not(any(feature = "tracing", feature = "log")))]
#[test]
fn a_snapshot_does_not_grow_while_nothing_listens() {
    let unobserved = size_of::<(&HeldConn, Stage)>();

    assert_eq!(size_of::<Snapshot<'_, HeldConn>>(), unobserved);
}
