//! Streams on a transaction, through its own portal and the one it lends:
//! what the connection's cursor answers reaches the caller.

use crate::asynchronous::{Executor as _, Portal as _, Transaction as _, Transactional as _};
use crate::query::Expect;
use crate::sync::{Executor as _, Portal as _, Transaction as _, Transactional as _};
use crate::tx::test_support::asynchronous::{HeldConn, now, read_async};
use crate::tx::test_support::probe;
use crate::tx::test_support::sync::{Conn, read};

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
#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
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
