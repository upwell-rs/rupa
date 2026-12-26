//! How the builder tests run a write: on a fake connection of a dialect.

use crate::dialect::DialectId;
use crate::error::ResultError;
use crate::exec::graph::tests::{Conn, Held};
use crate::exec::{ExecError, Execute, Write, now};

pub(super) fn conn(dialect: DialectId) -> Conn {
    Conn::new(dialect)
}

/// Executes `write` in both modes, which must send the same; the result, and
/// what was sent.
pub(super) fn execute<R: Send, W>(
    dialect: DialectId,
    write: impl Fn() -> Write<R, W>,
) -> (R, Vec<String>) {
    let blocking = conn(dialect);
    let awaited = Held::new(conn(dialect), None);

    let result = write().execute(&blocking).expect("writes");

    now(write().execute(&awaited)).expect("writes");

    assert_eq!(blocking.sent(), awaited.conn.sent(), "both modes agree");

    (result, blocking.sent())
}

/// The error `write` fails with on SQLite, which must have sent nothing.
pub(super) fn refused<R, W>(write: Write<R, W>) -> ResultError {
    refused_on(DialectId::Sqlite, write)
}

/// The error `write` fails with on `dialect`, which must have sent nothing.
pub(super) fn refused_on<R, W>(dialect: DialectId, write: Write<R, W>) -> ResultError {
    let conn = conn(dialect);
    let Err(error) = write.execute(&conn) else {
        panic!("expected a refused write");
    };

    assert!(conn.sent().is_empty());

    error.result_error().expect("a result error").clone()
}
