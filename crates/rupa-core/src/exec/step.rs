//! Finishing a query after its statement ran: [`Step`]. Most results decode
//! from that one outcome; a [`Paged`](crate::page::Paged) page past the end
//! needs a second statement that counts its rows.

use super::Outcome;
use crate::builder::counting;
use crate::error::ResultError;
use crate::ir::Statement;
use crate::query::{Output, Query, QueryResult};

/// What is left of a query after its statement ran: its result, or one
/// more statement to run.
#[derive(Debug)]
pub enum Step<R> {
    /// The result.
    Done(R),
    /// The result needs the outcome of one more statement.
    Then(Pending<R>),
}

/// A result that needs the outcome of one more statement: run
/// [`query`](Self::query) on the same executor (inside a transaction, the
/// same transaction) and pass its outcome to [`resume`](Self::resume).
///
/// The only one so far is a [`Paged`](crate::page::Paged) page past the
/// end, whose total is counted with `SELECT COUNT(*)` and the page's
/// filter.
#[derive(Debug)]
pub struct Pending<R> {
    result: R,
    count: Box<Query<i64>>,
}

impl<R: QueryResult> Pending<R> {
    /// The statement to run next.
    pub fn query(&self) -> &Query<i64> {
        &self.count
    }

    /// The result, completed with the outcome of [`query`](Self::query).
    pub fn resume(mut self, outcome: Outcome) -> Result<R, ResultError> {
        let total = outcome.decode_for(&self.count)?;

        if let Some(uncounted) = self.result.uncounted() {
            *uncounted = total;
        }

        Ok(self.result)
    }
}

impl<R: QueryResult> Query<R> {
    /// Shapes the outcome of this query's statement into `R`, or into the
    /// statement still to run. What [`execute`](crate::exec::Execute::execute) does on
    /// every executor:
    ///
    /// ```ignore
    /// let outcome = conn.run_statement(query.statement(), query.expect()).await?;
    /// let result = match query.finish(outcome)? {
    ///     Step::Done(result) => result,
    ///     Step::Then(pending) => {
    ///         let count = pending.query();
    ///         let outcome = conn.run_statement(count.statement(), count.expect()).await?;
    ///         pending.resume(outcome)?
    ///     }
    /// };
    /// ```
    pub fn finish(self, outcome: Outcome) -> Result<Step<R>, ResultError> {
        let mut result = match outcome {
            Outcome::Rows(mut cursor) => R::from_output_in(Output::Rows(&mut *cursor), &self),
            Outcome::Affected(n) => R::from_output_in(Output::Affected(n), &self),
        }?;

        if result.uncounted().is_none() {
            return Ok(Step::Done(result));
        }

        let Statement::Select(select) = self.into_statement() else {
            return Err(ResultError::ShapeMismatch);
        };

        Ok(Step::Then(Pending {
            result,
            count: Box::new(counting(select)),
        }))
    }
}
