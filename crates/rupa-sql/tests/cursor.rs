//! Server-side cursors for streamed batches: their SQL, the `CLOSE` a
//! dropped stream owes, and which statements batch on the server.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use std::num::NonZeroUsize;

use fixtures::User;
use rupa_core::DialectId;
use rupa_core::ir::Statement;
use rupa_core::prelude::*;
use rupa_sql::cursor::{CursorIds, OpenCursor, server_batch};

fn batch(n: usize) -> Option<NonZeroUsize> {
    NonZeroUsize::new(n)
}

#[test]
fn cursor_sql_names_the_cursor() {
    let ids = CursorIds::default();
    let first = ids.next();
    let second = ids.next();

    assert_ne!(first, second);
    assert_eq!(
        first.declare("SELECT 1"),
        "DECLARE \"rupa_0\" NO SCROLL CURSOR FOR SELECT 1"
    );
    assert_eq!(
        second.fetch(NonZeroUsize::new(50).expect("non-zero")),
        "FETCH 50 FROM \"rupa_1\""
    );
    assert_eq!(second.close(), "CLOSE \"rupa_1\"");
}

#[test]
fn an_open_cursor_is_taken_once() {
    let open = OpenCursor::default();
    let id = CursorIds::default().next();

    assert!(!open.is_open());
    assert_eq!(open.take(), None);

    open.opened(id);

    assert!(open.is_open());
    assert_eq!(open.take(), Some(id));
    assert_eq!(open.take(), None);

    open.opened(id);
    open.forget();

    assert!(!open.is_open());
}

#[test]
fn only_postgres_selects_in_a_transaction_batch_on_the_server() {
    let select: Statement = select::<User>().all().into_statement();
    let raw: Statement = raw().sql("SELECT 1").execute::<u64>().into_statement();
    let cases = [
        (DialectId::Postgres, &select, batch(10), true, batch(10)),
        (DialectId::Postgres, &select, None, true, None),
        (DialectId::Postgres, &select, batch(10), false, None),
        (DialectId::Postgres, &raw, batch(10), true, None),
        (DialectId::MySql, &select, batch(10), true, None),
        (DialectId::Sqlite, &select, batch(10), true, None),
    ];

    for (dialect, statement, size, in_tx, expected) in cases {
        assert_eq!(
            server_batch(dialect, statement, size, in_tx),
            expected,
            "{dialect:?}, in a transaction: {in_tx}"
        );
    }
}
