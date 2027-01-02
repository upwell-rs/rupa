//! The operations of a graph, and the statements they run.

use std::mem;

use crate::dialect::{Capability, DialectId, capabilities_of};
use crate::error::{ResultError, WriteError};
use crate::exec::Outcome;
use crate::ir::{Statement, TableRef};
use crate::model::same_key;
use crate::query::Expect;
use crate::value::Value;

use super::batch::Batch;
use super::delete::Delete;
use super::keys::{Input, NodeId, StoredColumn};
use super::row::Row;

/// How a dialect hands back the columns of an inserted row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadBack {
    /// With the insert's own `RETURNING`.
    Returning,
    /// With a `SELECT` by key after it, on the same connection.
    Select,
}

/// What the dialect a graph runs on asks of its statements.
#[derive(Debug, Clone, Copy)]
pub(super) struct Target {
    pub(super) back: ReadBack,
    pub(super) max_params: usize,
}

impl Target {
    pub(super) fn of(dialect: DialectId) -> Self {
        Self {
            back: match capabilities_of(dialect).contains(&Capability::Returning) {
                true => ReadBack::Returning,
                false => ReadBack::Select,
            },
            max_params: dialect.max_params(),
        }
    }
}

/// An operation of a graph, skipped unless its condition holds.
#[derive(Debug)]
pub(super) struct Step {
    pub(super) op: Op,
    pub(super) when: Option<When>,
}

impl From<Op> for Step {
    fn from(op: Op) -> Self {
        Self { op, when: None }
    }
}

impl Step {
    /// Whether it updates a row of `table`.
    pub(super) fn updates(&self, table: TableRef) -> bool {
        matches!(&self.op, Op::Row(row) if row.updates(table))
    }
}

/// A condition of an operation: what became of an earlier update. That of a
/// skipped update never holds, so what depends on it is skipped too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct When {
    pub(super) node: NodeId,
    pub(super) fate: Fate,
}

impl When {
    /// Whether `when`, if any, holds after the operations `earlier`.
    pub(super) fn holds(when: Option<Self>, earlier: &[Step]) -> bool {
        when.is_none_or(|Self { node, fate }| {
            row_at(earlier, node).is_some_and(|row| row.fate() == Some(fate))
        })
    }
}

/// What became of a row to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    /// It is written.
    Written,
    /// There is no such row.
    Missing,
}

/// One step of a graph.
#[derive(Debug)]
pub(super) enum Op {
    /// Writes a row.
    Row(Row),
    /// Inserts rows nothing refers to.
    Batch(Batch),
    /// Deletes the rows that are not in a list.
    Delete(Box<Delete>),
    /// Checks a joined row, without a statement.
    Linked(Linked),
    /// Fails: a row that can't be written, if it comes to that.
    Refused(WriteError),
}

impl Op {
    /// The operation's next statement; `None` when it has none to run.
    pub(super) fn start(
        &mut self,
        earlier: &[Step],
        target: Target,
    ) -> Result<Option<Running>, WriteError> {
        Ok(match self {
            Op::Row(row) => Some(row.start(earlier, target.back)),
            Op::Batch(batch) => batch.start(earlier, target.max_params),
            Op::Delete(delete) => delete.start(earlier, target.max_params),
            Op::Linked(linked) => {
                linked.check(earlier)?;

                None
            }
            Op::Refused(error) => return Err(error.clone()),
        })
    }

    /// Takes the outcome of a statement of the operation, which `answer`
    /// describes.
    pub(super) fn take(&mut self, answer: Answer, outcome: Outcome) -> Result<(), ResultError> {
        match (self, answer, outcome) {
            (Op::Row(row), Answer::Count, Outcome::Affected(written)) => row.count(written),
            (Op::Row(row), Answer::Row, Outcome::Rows(mut cursor)) => row.read(&mut *cursor),
            (Op::Batch(batch), Answer::Count, Outcome::Affected(written)) => batch.count(written),
            (Op::Delete(_), Answer::Count, Outcome::Affected(_)) => Ok(()),
            (Op::Delete(delete), Answer::Rows, Outcome::Rows(mut cursor)) => {
                delete.read(&mut *cursor)
            }
            _ => Err(ResultError::ShapeMismatch),
        }
    }

    /// Whether it is an update that found no row, so none is read back.
    pub(super) fn is_missing(&self) -> bool {
        matches!(self, Op::Row(row) if row.fate() == Some(Fate::Missing))
    }

    /// Whether no statement follows the one whose outcome was taken last,
    /// but for the one reading its row back.
    pub(super) fn is_done(&self) -> bool {
        match self {
            Op::Row(_) | Op::Linked(_) | Op::Refused(_) => true,
            Op::Batch(batch) => batch.is_done(),
            Op::Delete(delete) => delete.is_done(),
        }
    }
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
    /// The keys of any number of rows.
    Rows,
}

impl Answer {
    /// The result shape to ask an executor for.
    pub(super) fn expect(self) -> Expect {
        match self {
            Answer::Count => Expect::Affected,
            Answer::Row => Expect::AtMostOne,
            Answer::Rows => Expect::Many,
        }
    }
}

impl Linked {
    /// Fails unless each pair holds one value, and not `NULL`, which refers
    /// to no row.
    pub(super) fn check(&mut self, earlier: &[Step]) -> Result<(), WriteError> {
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
pub(super) fn resolve(input: Input, earlier: &[Step]) -> Value {
    match input {
        Input::Value(value) => value,
        stored => resolved(&stored, earlier).clone(),
    }
}

/// The value of `input`, borrowed, whose row is among the operations run
/// before.
pub(super) fn resolved<'s>(input: &'s Input, earlier: &'s [Step]) -> &'s Value {
    match input {
        Input::Value(value) => value,
        Input::Stored(StoredColumn { node, at }) => row_at(earlier, *node)
            .and_then(|row| row.found(*at))
            .expect("a graph's rows refer to rows written before them"),
    }
}

/// The row `node` among the operations `earlier`.
fn row_at(earlier: &[Step], node: NodeId) -> Option<&Row> {
    match earlier.get(node.0) {
        Some(Step {
            op: Op::Row(row), ..
        }) => Some(row),
        _ => None,
    }
}
