//! What the fake connections stream.

use std::mem;

use crate::ir::Statement;
use crate::raw;
use crate::row::Row;
use crate::value::Value;

/// A stream of one row on the fake connection `C`, which sends a statement
/// for each part of it: for the row, for its end and beside it.
pub(crate) struct OneRow<'c, C> {
    pub(super) conn: &'c C,
    row: Vec<Value>,
    read: bool,
}

impl<'c, C> OneRow<'c, C> {
    pub(super) fn new(conn: &'c C) -> Self {
        Self {
            conn,
            row: vec![Value::I64(1)],
            read: false,
        }
    }

    /// The row, the first time it is asked for.
    pub(super) fn next(&mut self) -> Option<&dyn Row> {
        (!mem::replace(&mut self.read, true)).then_some(&self.row as &dyn Row)
    }
}

/// A statement to send on a fake connection.
pub(crate) fn probe() -> Statement {
    raw().sql("SELECT 1").affected().into_statement()
}
