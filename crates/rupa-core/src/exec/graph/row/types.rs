//! A row and how it is written.

use crate::column::ColumnMeta;
use crate::exec::graph::columns::Columns;
use crate::exec::graph::op::Fate;
use crate::ir::TableRef;
use crate::value::Value;

/// A row to write, and what is read back from it.
#[derive(Debug)]
pub(in crate::exec::graph) struct Row {
    pub(super) table: TableRef,
    pub(super) columns: &'static [ColumnMeta],
    pub(super) key: &'static [&'static str],
    pub(super) write: RowWrite,
    pub(super) wanted: Vec<&'static ColumnMeta>,
    pub(super) found: Vec<Value>,
    pub(super) may_miss: bool,
    pub(super) fate: Option<Fate>,
}

/// How a [`Row`] is written.
#[derive(Debug)]
pub(super) enum RowWrite {
    /// Inserts a row of these values.
    Insert(Columns),
    /// Sets columns of the one row with the values of `filter`: its key and
    /// its links.
    Update { set: Columns, filter: Columns },
}
