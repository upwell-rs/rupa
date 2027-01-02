//! New rows without rows below them, written together.

use std::cmp::Ordering;
use std::collections::VecDeque;

use crate::error::{ResultError, WriteError};
use crate::ir::{ExprNode, Insert, Statement, TableRef};
use crate::model::chunk_len;

use super::keys::Input;
use super::op::{Answer, Running, Step, When, resolve};

/// New rows of one table with the same columns, which nothing refers to: in
/// as few multi-row inserts as the dialect's parameter limit allows.
#[derive(Debug)]
pub(super) struct Batch {
    table: TableRef,
    columns: Vec<&'static str>,
    rows: VecDeque<BatchRow>,
    sent: usize,
}

/// A row of a [`Batch`], left out unless its condition holds.
#[derive(Debug)]
struct BatchRow {
    when: Option<When>,
    values: Vec<Input>,
}

impl Batch {
    /// A batch of the one row with `values`, written under `when`.
    pub(super) fn new(
        table: TableRef,
        values: Vec<(&'static str, Input)>,
        when: Option<When>,
    ) -> Self {
        let (columns, values) = values.into_iter().unzip();

        Self {
            table,
            columns,
            rows: VecDeque::from([BatchRow { when, values }]),
            sent: 0,
        }
    }

    /// Adds the rows of `other`, or gives it back when it writes other
    /// columns.
    pub(super) fn append(&mut self, mut other: Self) -> Result<(), Self> {
        if self.table != other.table || self.columns != other.columns {
            return Err(other);
        }

        self.rows.append(&mut other.rows);

        Ok(())
    }

    /// Puts every row that has no condition yet under `when`.
    pub(super) fn require(&mut self, when: When) {
        for row in &mut self.rows {
            row.when.get_or_insert(when);
        }
    }

    /// Inserts the next rows, at most `max_params` values; `None` when no
    /// row is left to write.
    pub(super) fn start(&mut self, earlier: &[Step], max_params: usize) -> Option<Running> {
        let most = chunk_len(max_params, 0, self.columns.len());
        let mut rows = Vec::new();

        while rows.len() < most
            && let Some(row) = self.rows.pop_front()
        {
            if When::holds(row.when, earlier) {
                let values = row.values.into_iter();

                rows.push(
                    values
                        .map(|value| ExprNode::Value(resolve(value, earlier)))
                        .collect(),
                );
            }
        }

        self.sent = rows.len();

        (!rows.is_empty()).then(|| Running {
            statement: Statement::Insert(Insert {
                table: self.table,
                columns: self.columns.clone(),
                rows,
                returning: None,
                on_conflict: None,
            }),
            answer: Answer::Count,
            read: None,
        })
    }

    /// Checks that the statement wrote each of its rows.
    pub(super) fn count(&self, written: u64) -> Result<(), ResultError> {
        match usize::try_from(written).map(|written| written.cmp(&self.sent)) {
            Ok(Ordering::Equal) => Ok(()),
            Ok(Ordering::Less) => Err(WriteError::NotFound { table: self.table }.into()),
            Ok(Ordering::Greater) | Err(_) => Err(ResultError::TooManyRows),
        }
    }

    /// Whether every row is written.
    pub(super) fn is_done(&self) -> bool {
        self.rows.is_empty()
    }
}
