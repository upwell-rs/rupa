//! The operations of a graph, and the statements they run.

use std::mem;

use crate::error::WriteError;
use crate::ir::{Statement, TableRef};
use crate::model::same_key;
use crate::query::Expect;
use crate::value::Value;

use super::keys::{Input, StoredColumn};
use super::row::Row;

/// How a dialect hands back the columns of an inserted row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadBack {
    /// With the insert's own `RETURNING`.
    Returning,
    /// With a `SELECT` by key after it, on the same connection.
    Select,
}

/// One step of a graph.
#[derive(Debug)]
pub(super) enum Op {
    /// Writes a row.
    Row(Row),
    /// Checks a joined row, without a statement.
    Linked(Linked),
}

/// A check that a joined row is the one a written row refers to: each pair
/// holds the referring column's value and the joined row's.
#[derive(Debug)]
pub(super) struct Linked {
    pub(super) table: TableRef,
    pub(super) pairs: Vec<(Input, Input)>,
}

/// A statement waiting for its outcome, what it answers, and the statement
/// `read` that reads the row back once this one wrote it.
#[derive(Debug)]
pub(super) struct Running {
    pub(super) statement: Statement,
    pub(super) answer: Answer,
    pub(super) read: Option<Statement>,
}

/// What a statement of a graph answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    /// How many rows it wrote.
    Count,
    /// The row's wanted columns.
    Row,
}

impl Answer {
    /// The result shape to ask an executor for.
    pub(super) fn expect(self) -> Expect {
        match self {
            Answer::Count => Expect::Affected,
            Answer::Row => Expect::AtMostOne,
        }
    }
}

impl Linked {
    /// Fails unless each pair holds one value, and not `NULL`, which refers
    /// to no row.
    pub(super) fn check(&mut self, earlier: &[Op]) -> Result<(), WriteError> {
        let holds = mem::take(&mut self.pairs).into_iter().all(|(from, to)| {
            let from = resolve(from, earlier);

            !from.is_null() && same_key(&from, &resolve(to, earlier))
        });

        match holds {
            true => Ok(()),
            false => Err(WriteError::NotLinked { table: self.table }),
        }
    }
}

/// The value of `input`, whose row is among the operations run before.
pub(super) fn resolve(input: Input, earlier: &[Op]) -> Value {
    match input {
        Input::Value(value) => value,
        Input::Stored(StoredColumn { node, at }) => match earlier.get(node.0) {
            Some(Op::Row(row)) => row.found(at).cloned(),
            _ => None,
        }
        .expect("a graph's rows refer to rows written before them"),
    }
}
