//! Streams on a transaction, through its own portal and the one it lends:
//! what the connection's cursor answers reaches the caller.

use std::future::poll_fn;

use crate::asynchronous::{Executor as _, Portal as _, Transaction as _, Transactional as _};
use crate::query::Expect;
use crate::row::{AsyncRowCursor, RowCursor};
use crate::sync::{Executor as _, Portal as _, Transaction as _, Transactional as _};
use crate::tx::test_support::asynchronous::{HeldConn, now};
use crate::tx::test_support::probe;
use crate::tx::test_support::sync::Conn;

/// Reads `cursor` to its end and counts its rows, with a statement beside
/// each.
fn read(cursor: &mut impl RowCursor) -> usize {
    let mut rows = 0;

    while let Some(row) = cursor.next_row() {
        assert!(row.is_ok());
        assert!(matches!(
            cursor.run_beside(&probe(), Expect::Affected),
            Some(Ok(_))
        ));

        rows += 1;
    }

    rows
}

/// [`read`] of an async cursor, which is then ended.
fn read_async(cursor: &mut impl AsyncRowCursor) -> usize {
    let mut rows = 0;

    while let Some(read) = now(poll_fn(|cx| {
        cursor
            .poll_next_row(cx)
            .map(|row| row.map(|row| row.is_ok()))
    })) {
        let beside = now(poll_fn(|cx| {
            cursor.poll_beside(cx, &probe(), Expect::Affected)
        }));

        assert!(read);
        assert!(matches!(beside, Some(Ok(_))));

        rows += 1;
    }

    assert!(now(poll_fn(|cx| cursor.poll_end(cx))).is_ok());

    rows
}

#[test]
fn a_sync_transaction_streams() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");
    let mut cursor = tx.cursor(probe(), Expect::Many, None).expect("opened");

    assert_eq!(read(&mut cursor), 1);

    let portal = tx.portal().expect("the connection streams");
    let mut cursor = portal
        .cursor_dyn(probe(), Expect::Many, None)
        .expect("opened");

    assert_eq!(read(&mut cursor), 1);
    assert!(portal.run_dyn(&probe(), Expect::Affected).is_ok());

    drop(cursor);
    tx.commit().expect("committed");
}

#[test]
fn an_async_transaction_streams() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");
    let mut cursor = tx.cursor(probe(), Expect::Many, None).expect("opened");

    assert_eq!(read_async(&mut cursor), 1);

    let portal = tx.portal().expect("the connection streams");
    let mut cursor = portal
        .cursor_dyn(probe(), Expect::Many, None)
        .expect("opened");

    assert_eq!(read_async(&mut cursor), 1);
    assert!(now(portal.run_dyn(&probe(), Expect::Affected)).is_ok());

    drop(cursor);
    now(tx.commit()).expect("committed");
}

// With a feature that listens, the transaction lends a portal of its own.
#[cfg(not(any(feature = "tracing", feature = "log")))]
#[test]
fn a_transaction_lends_the_connections_own_portal_while_nothing_listens() {
    let conn = Conn::default();
    let held = HeldConn::new();
    let tx = conn.begin().expect("begun");
    let held_tx = now(held.begin()).expect("begun");
    let lent = tx.portal().expect("the connection streams");
    let held_lent = held_tx.portal().expect("the connection streams");

    assert!(std::ptr::addr_eq(lent, &conn));
    assert!(std::ptr::addr_eq(held_lent, &held));
}
