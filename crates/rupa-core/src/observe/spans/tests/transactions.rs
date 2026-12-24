//! Real transaction guards of both modes, on the fake connections of the
//! transaction tests.

use tracing::Level;

use super::capture::{Capture, Log};
use crate::asynchronous::{Executor as _, Transaction as _, Transactional as _};
use crate::query::Expect;
use crate::raw;
use crate::sync::{Executor as _, Transaction as _, Transactional as _};
use crate::tx::test_support::asynchronous::{HeldConn, now, poll_once_and_drop};
use crate::tx::test_support::sync::Conn;

/// Each span's name, parent and outcome.
fn spans(log: &Log) -> Vec<(&str, Option<usize>, Option<&str>)> {
    log.spans
        .iter()
        .map(|span| (span.name, span.parent, span.field("outcome")))
        .collect()
}

/// Each event's parent span and outcome.
fn events(log: &Log) -> Vec<(Option<usize>, Option<&str>)> {
    log.events
        .iter()
        .map(|event| (event.parent, event.field("outcome")))
        .collect()
}

/// What a statement in a transaction, then one in its savepoint, look like
/// when both are committed.
fn assert_nested(log: &Log) {
    assert_eq!(
        spans(log),
        [
            ("transaction", None, Some("committed")),
            ("statement", Some(0), Some("succeeded")),
            ("transaction", Some(0), Some("committed")),
            ("statement", Some(2), Some("succeeded")),
        ]
    );
    assert_eq!(
        events(log),
        [
            (Some(1), Some("succeeded")),
            (Some(3), Some("succeeded")),
            (Some(2), Some("committed")),
            (Some(0), Some("committed")),
        ]
    );
    assert!(log.events.iter().all(|event| event.level == Level::DEBUG));
    assert!(log.entered.is_empty());
}

/// A savepoint dropped in a transaction that is rolled back, then a dropped
/// transaction.
fn assert_ends(log: &Log) {
    assert_eq!(
        spans(log),
        [
            ("transaction", None, Some("rolled_back")),
            ("transaction", Some(0), Some("dropped")),
            ("transaction", None, Some("dropped")),
        ]
    );
    assert_eq!(
        events(log),
        [
            (Some(1), Some("dropped")),
            (Some(0), Some("rolled_back")),
            (Some(2), Some("dropped")),
        ]
    );
}

#[test]
fn sync_statements_belong_to_their_transaction_and_savepoint() {
    let capture = Capture::new(Level::DEBUG);
    let conn = Conn::default();
    let query = raw().sql("DELETE FROM users").affected();

    capture.during(|| {
        let tx = conn.begin().expect("begun");

        tx.execute(query.statement(), Expect::Affected)
            .expect("executed");

        let savepoint = tx.begin().expect("a savepoint");

        savepoint
            .execute(query.statement(), Expect::Affected)
            .expect("executed");
        savepoint.commit().expect("released");
        tx.commit().expect("committed");
    });

    assert_nested(&capture.log());
}

#[test]
fn sync_transactions_are_reported_as_they_end() {
    let capture = Capture::new(Level::DEBUG);
    let conn = Conn::default();

    capture.during(|| {
        let tx = conn.begin().expect("begun");

        drop(tx.begin().expect("a savepoint"));
        tx.rollback().expect("rolled back");
        drop(conn.begin().expect("begun again"));
    });

    assert_ends(&capture.log());
}

#[test]
fn async_statements_belong_to_their_transaction_and_savepoint() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();
    let query = raw().sql("DELETE FROM users").affected();

    capture.during(|| {
        let tx = now(conn.begin()).expect("begun");

        now(tx.execute(query.statement(), Expect::Affected)).expect("executed");

        let savepoint = now(tx.begin()).expect("a savepoint");

        now(savepoint.execute(query.statement(), Expect::Affected)).expect("executed");
        now(savepoint.commit()).expect("released");
        now(tx.commit()).expect("committed");
    });

    assert_nested(&capture.log());
}

#[test]
fn async_transactions_are_reported_as_they_end() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let tx = now(conn.begin()).expect("begun");

        drop(now(tx.begin()).expect("a savepoint"));
        now(tx.rollback()).expect("rolled back");
        drop(now(conn.begin()).expect("begun again"));
    });

    assert_ends(&capture.log());
}

#[test]
fn a_cancelled_async_commit_is_reported_as_dropped() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let tx = now(conn.begin()).expect("begun");

        conn.hold(true);

        assert!(poll_once_and_drop(tx.commit()), "COMMIT is in flight");
    });

    let log = capture.log();

    assert_eq!(spans(&log), [("transaction", None, Some("dropped"))]);
    assert_eq!(events(&log), [(Some(0), Some("dropped"))]);
    assert!(log.entered.is_empty());
}
