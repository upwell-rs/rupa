//! Finishing a query after its statement ran: [`Step`]. Most results decode
//! from that one outcome. A result that needs more statements asks for them
//! one at a time, each built from the outcomes before it: a
//! [`Paged`](crate::page::Paged) page past the end counts its rows, and a
//! model's `#[loaded]` fields select their rows by the keys of the rows
//! read before them.

use std::fmt;

use super::Outcome;
use crate::builder::counting;
use crate::error::ResultError;
use crate::ir::Statement;
use crate::model::Chain;
use crate::query::{Expect, Output, Query, QueryResult};

/// What is left of a query after a statement ran: its result, or one
/// more statement to run.
#[derive(Debug)]
pub enum Step<R> {
    /// The result.
    Done(R),
    /// The result needs the outcome of one more statement.
    Then(Pending<R>),
}

/// A result that needs the outcome of one more statement: run
/// [`statement`](Self::statement) on the same executor (inside a
/// transaction, the same transaction) and pass its outcome to
/// [`resume`](Self::resume), which may ask for another one.
///
/// A model's `#[loaded]` fields select their rows first, a field and a
/// chunk of parent keys at a time; then a [`Paged`](crate::page::Paged)
/// page past the end counts its total with `SELECT COUNT(*)` and the
/// page's filter.
pub struct Pending<R> {
    result: R,
    load: Option<Box<dyn Chain<R>>>,
    count: Option<Box<Query<i64>>>,
}

impl<R: fmt::Debug> fmt::Debug for Pending<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("result", &self.result)
            .field("load", &self.load.as_ref().map(|load| load.statement()))
            .field("count", &self.count)
            .finish()
    }
}

impl<R: QueryResult> Pending<R> {
    /// The statement to run next.
    pub fn statement(&self) -> &Statement {
        match (&self.load, &self.count) {
            (Some(load), _) => load.statement(),
            (None, Some(count)) => count.statement(),
            (None, None) => unreachable!("a pending result has a statement to run"),
        }
    }

    /// The result shape [`statement`](Self::statement) yields.
    pub fn expect(&self) -> Expect {
        match (&self.load, &self.count) {
            (Some(_), _) => Expect::Many,
            (None, Some(count)) => count.expect(),
            (None, None) => unreachable!("a pending result has a statement to run"),
        }
    }

    /// Reads the outcome of [`statement`](Self::statement): the result, or
    /// the statement still to run.
    pub fn resume(mut self, outcome: Outcome) -> Result<Step<R>, ResultError> {
        if let Some(load) = &mut self.load {
            if load.feed(&mut self.result, outcome)? {
                self.load = None;
            }
        } else if let Some(count) = self.count.take() {
            let total = outcome.decode_for(&count)?;

            if let Some(uncounted) = self.result.uncounted() {
                *uncounted = total;
            }
        }

        Ok(self.step())
    }

    /// Done once nothing is left to run.
    fn step(self) -> Step<R> {
        match (&self.load, &self.count) {
            (None, None) => Step::Done(self.result),
            _ => Step::Then(self),
        }
    }
}

impl<R: QueryResult> Query<R> {
    /// Shapes the outcome of this query's statement into `R`, or into the
    /// statement still to run. What [`execute`](crate::exec::Execute::execute) does on
    /// every executor:
    ///
    /// ```ignore
    /// let outcome = conn.run_statement(query.statement(), query.expect()).await?;
    /// let mut step = query.finish(outcome)?;
    /// let result = loop {
    ///     match step {
    ///         Step::Done(result) => break result,
    ///         Step::Then(pending) => {
    ///             let outcome = conn.run_statement(pending.statement(), pending.expect()).await?;
    ///             step = pending.resume(outcome)?;
    ///         }
    ///     }
    /// };
    /// ```
    pub fn finish(self, outcome: Outcome) -> Result<Step<R>, ResultError> {
        let (mut result, load) = match (outcome, self.loads()) {
            (Outcome::Rows(mut cursor), Some(hook)) => hook.decode(&mut *cursor, |rows| {
                R::from_output_in(Output::Rows(rows), &self)
            })?,
            (Outcome::Rows(mut cursor), None) => {
                (R::from_output_in(Output::Rows(&mut *cursor), &self)?, None)
            }
            (Outcome::Affected(n), _) => (R::from_output_in(Output::Affected(n), &self)?, None),
        };
        let count = match result.uncounted() {
            None => None,
            Some(_) => {
                let Statement::Select(select) = self.into_statement() else {
                    return Err(ResultError::ShapeMismatch);
                };

                Some(Box::new(counting(select)))
            }
        };

        Ok(Pending {
            result,
            load,
            count,
        }
        .step())
    }
}
