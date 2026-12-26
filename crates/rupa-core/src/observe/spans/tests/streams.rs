//! Streams in transactions and snapshots of both modes, on the fake
//! connections of the transaction tests: whatever part of a stream sends a
//! statement, it is reported inside the transaction.

use std::future::poll_fn;

use tracing::Level;

use super::capture::{Capture, Log};
use crate::asynchronous::{
    self, Blocking, Executor as _, Portal as _, Snapshot, Transaction as _, Transactional as _,
    TxConnection as _,
};
use crate::prepared::StaticQuery;
use crate::query::Expect;
use crate::raw;
use crate::row::{AsyncRowCursor, RowCursor};
use crate::sync::{
    self, Executor as _, Portal as _, Transaction as _, Transactional as _, begin_snapshot,
};
use crate::tx::TxOptions;
use crate::tx::test_support::asynchronous::{HeldConn, now};
use crate::tx::test_support::sync::Conn;
use crate::tx::test_support::{Fake, probe};

/// Checks that `log` holds one transaction which ended as `outcome`, with
/// every one of `statements` in it.
fn assert_inside(log: &Log, outcome: &str, statements: usize) {
    let (transaction, inside) = log.spans.split_first().expect("a transaction");

    assert_eq!(
        (transaction.name, transaction.parent),
        ("transaction", None)
    );
    assert_eq!(transaction.field("outcome"), Some(outcome));
    assert_eq!(inside.len(), statements);

    for statement in inside {
        assert_eq!((statement.name, statement.parent), ("statement", Some(0)));
    }

    assert!(log.entered.is_empty());
}

/// Reads the row of `cursor` and its end, with a statement beside: three
/// statements.
fn read(mut cursor: impl RowCursor) {
    assert!(matches!(cursor.next_row(), Some(Ok(_))));
    assert!(matches!(
        cursor.run_beside(&probe(), Expect::Affected),
        Some(Ok(_))
    ));
    assert!(cursor.next_row().is_none());
}

/// Polls a row of `cursor`: whether there was one.
fn row(cursor: &mut impl AsyncRowCursor) -> bool {
    now(poll_fn(|cx| {
        cursor.poll_next_row(cx).map(|row| row.is_some())
    }))
}

/// [`read`] of an async cursor, which is then ended: four statements.
fn read_async(mut cursor: impl AsyncRowCursor) {
    assert!(row(&mut cursor));
    assert!(matches!(
        now(poll_fn(|cx| cursor.poll_beside(
            cx,
            &probe(),
            Expect::Affected
        ))),
        Some(Ok(_))
    ));
    assert!(!row(&mut cursor));
    assert!(now(poll_fn(|cx| cursor.poll_end(cx))).is_ok());
}

#[test]
fn a_sync_stream_belongs_to_its_transaction() {
    let capture = Capture::new(Level::DEBUG);
    let conn = Conn::default();

    capture.during(|| {
        let tx = conn.begin().expect("begun");

        read(tx.cursor(probe(), Expect::Many, None).expect("opened"));
        tx.commit().expect("committed");
    });

    assert_inside(&capture.log(), "committed", 4);
}

#[test]
fn an_async_stream_belongs_to_its_transaction() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let tx = now(conn.begin()).expect("begun");

        read_async(tx.cursor(probe(), Expect::Many, None).expect("opened"));
        now(tx.commit()).expect("committed");
    });

    assert_inside(&capture.log(), "committed", 4);
}

#[test]
fn what_an_erased_sync_transaction_runs_belongs_to_it() {
    let capture = Capture::new(Level::DEBUG);
    let conn = Conn::default();

    capture.during(|| {
        let tx = conn.begin().expect("begun");
        let portal = tx.portal().expect("the connection streams");

        read(
            portal
                .cursor_dyn(probe(), Expect::Many, None)
                .expect("opened"),
        );
        read(
            portal
                .snapshot_cursor_dyn(probe(), Expect::Many, None)
                .expect("opened"),
        );
        portal.run_dyn(&probe(), Expect::Affected).expect("ran");
        tx.commit().expect("committed");
    });

    assert_inside(&capture.log(), "committed", 9);
}

#[test]
fn what_an_erased_async_transaction_runs_belongs_to_it() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let tx = now(conn.begin()).expect("begun");
        let portal = tx.portal().expect("the connection streams");

        read_async(
            portal
                .cursor_dyn(probe(), Expect::Many, None)
                .expect("opened"),
        );
        read_async(
            portal
                .snapshot_cursor_dyn(probe(), Expect::Many, None)
                .expect("opened"),
        );
        now(portal.run_dyn(&probe(), Expect::Affected)).expect("ran");
        now(tx.commit()).expect("committed");
    });

    assert_inside(&capture.log(), "committed", 9);
}

#[test]
fn a_sync_snapshot_holds_what_runs_within_it() {
    let capture = Capture::new(Level::DEBUG);
    let conn = Conn::default();

    capture.during(|| {
        let snapshot = begin_snapshot(&conn).expect("begun");

        sync::within_snapshot(snapshot.as_ref(), || {
            conn.execute(&probe(), Expect::Affected)
        })
        .expect("ran");
    });

    assert_inside(&capture.log(), "dropped", 1);
}

/// Opens a snapshot on `conn` and runs a statement within it.
fn snapshot(conn: &HeldConn) -> Snapshot<'_, HeldConn> {
    let mut snapshot = Snapshot::claim(conn)
        .expect("the slot is free")
        .expect("no transaction is open");
    let begin = snapshot.begin();

    snapshot.answered(&now(conn.control(begin)));

    asynchronous::within_snapshot(Some(&snapshot), || {
        now(conn.execute(&probe(), Expect::Affected))
    })
    .expect("ran");

    snapshot
}

#[test]
fn what_runs_before_an_async_snapshot_began_is_outside_it() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let mut snapshot = Snapshot::claim(&conn)
            .expect("the slot is free")
            .expect("no transaction is open");
        let run = |snapshot: &Snapshot<'_, _>| {
            asynchronous::within_snapshot(Some(snapshot), || {
                now(conn.execute(&probe(), Expect::Affected))
            })
            .expect("ran");
        };

        snapshot.begin();
        run(&snapshot);
        snapshot.answered(&Ok(()));
        run(&snapshot);
    });

    let log = capture.log();
    let spans: Vec<_> = log
        .spans
        .iter()
        .map(|span| (span.name, span.parent))
        .collect();

    assert_eq!(
        spans,
        [
            ("transaction", None),
            ("statement", None),
            ("statement", Some(0)),
        ]
    );
}

#[test]
fn an_async_snapshot_is_committed_once_its_commit_succeeded() {
    let capture = Capture::new(Level::DEBUG);
    let conn = HeldConn::new();

    capture.during(|| {
        let mut snapshot = snapshot(&conn);

        snapshot.commit();
        snapshot.answered(&Ok(()));
    });

    assert_inside(&capture.log(), "committed", 1);
}

#[test]
fn an_async_snapshot_is_dropped_unless_its_commit_succeeded() {
    let conn = HeldConn::new();
    let (open, in_flight) = (Capture::new(Level::DEBUG), Capture::new(Level::DEBUG));

    open.during(|| drop(snapshot(&conn)));
    in_flight.during(|| {
        snapshot(&conn).commit();
    });

    assert_inside(&open.log(), "dropped", 1);
    assert_inside(&in_flight.log(), "dropped", 1);
}

#[test]
fn an_async_snapshot_reports_a_refused_begin_and_commit() {
    let conn = HeldConn::new();
    let (opening, ending) = (Capture::new(Level::DEBUG), Capture::new(Level::DEBUG));
    let refused = Err::<(), _>(Fake::Refused);

    opening.during(|| {
        let mut snapshot = Snapshot::claim(&conn)
            .expect("the slot is free")
            .expect("no transaction is open");

        snapshot.begin();
        snapshot.answered(&refused);
    });
    ending.during(|| {
        let mut snapshot = snapshot(&conn);

        snapshot.commit();
        snapshot.answered(&refused);
    });

    assert_inside(&opening.log(), "failed", 0);
    assert_inside(&ending.log(), "failed", 1);
    assert_eq!(opening.log().events[0].field("failed_step"), Some("begin"));
    assert_eq!(ending.log().events[1].field("failed_step"), Some("commit"));
}

#[test]
fn an_async_transaction_on_a_blocking_connection_holds_its_statements() {
    static PROBE: StaticQuery<u64> = StaticQuery::new(|| raw().sql("SELECT 1").affected());

    let capture = Capture::new(Level::DEBUG);
    let conn = Blocking(Conn::default());

    capture.during(|| {
        let tx = now(asynchronous::Tx::begin(&conn, TxOptions::default())).expect("begun");

        now(tx.execute(&probe(), Expect::Affected)).expect("ran");
        now(tx.execute_bound(PROBE.bind(&[]), Expect::Affected)).expect("ran");
        drop(tx.execute(&probe(), Expect::Affected));
        now(tx.commit()).expect("committed");
    });

    assert_inside(&capture.log(), "committed", 2);
}
