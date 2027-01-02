//! [`Script`]: a write as the statements it runs, behind one object-safe
//! trait, so that any connection can run it, an erased one too.

use std::mem;

use super::Graph;
use super::write::{Read, Yields};
use crate::dialect::DialectId;
use crate::error::ResultError;
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::query::Expect;

/// A write that is ready to run, whatever it gives back: that is read before
/// the last statement counts as run, so that a result which can't be read
/// rolls the write back. Not public API.
#[doc(hidden)]
pub trait Script {
    /// Makes the write ready to run on `dialect`, or fails if it can't.
    /// Comes before anything else, and before a transaction begins.
    fn prepare(&mut self, dialect: DialectId) -> Result<(), ResultError>;

    /// Whether the write is at most one statement on `dialect`, which is
    /// atomic without a transaction. Ask before it runs.
    fn is_one_statement(&self, dialect: DialectId) -> bool;

    /// The next statement to run, and the result shape it yields; `None` once
    /// everything is written and the result is read.
    fn next(&mut self, dialect: DialectId) -> Result<Option<(&Statement, Expect)>, ResultError>;

    /// Takes the outcome of the statement [`next`](Self::next) returned.
    fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError>;
}

/// The statements that read the result of a write after its rows are written.
pub(super) trait ReadBack<R>: Send {
    /// The next statement to run, if there is one left.
    fn next(&self) -> Option<(&Statement, Expect)>;

    /// Takes the outcome of the statement [`next`](Self::next) returned.
    fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError>;

    /// The result, once there is no statement left.
    fn finish(self: Box<Self>) -> Result<R, ResultError>;
}

/// The [`Script`] of a write that gives back an `R`: its graph, then what
/// reads the result.
pub(crate) struct Program<R> {
    graph: Graph,
    yields: Yields,
    read: Read<R>,
    reading: Option<Box<dyn ReadBack<R>>>,
    result: Option<R>,
}

impl<R> Program<R> {
    /// Runs `graph`, and makes the result with `read` of what `yields` has it
    /// yield.
    pub(super) fn new(graph: Graph, yields: Yields, read: Read<R>) -> Self {
        Self {
            graph,
            yields,
            read,
            reading: None,
            result: None,
        }
    }

    /// The result.
    ///
    /// # Panics
    ///
    /// If the write has not run to its end.
    pub(crate) fn into_result(self) -> R {
        self.result
            .expect("expected a write run to its end before its result is taken")
    }
}

impl<R> Script for Program<R> {
    fn prepare(&mut self, dialect: DialectId) -> Result<(), ResultError> {
        (self.yields)(&mut self.graph, dialect);

        self.graph.ensure_runnable(dialect)
    }

    fn is_one_statement(&self, dialect: DialectId) -> bool {
        match self.read {
            Read::Values(_) | Read::Written(_) => self.graph.is_one_statement(dialect),
            Read::Keys(_) => self.graph.steps.is_empty(),
        }
    }

    fn next(&mut self, dialect: DialectId) -> Result<Option<(&Statement, Expect)>, ResultError> {
        if self.result.is_some() {
            return Ok(None);
        }

        if self.reading.is_none() {
            if self.graph.next(dialect)?.is_some() {
                return self.graph.next(dialect);
            }

            let graph = mem::take(&mut self.graph);
            let written = graph.written();
            let values = graph.finish()?;

            match self.read {
                Read::Values(read) => self.result = Some(read(values)?),
                Read::Written(read) => self.result = Some(read(written)?),
                Read::Keys(begin) => self.reading = Some(begin(values, dialect)),
            }
        }

        if let Some(done) = self.reading.take_if(|reading| reading.next().is_none()) {
            self.result = Some(done.finish()?);
        }

        Ok(self.reading.as_deref().and_then(ReadBack::next))
    }

    fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        match &mut self.reading {
            Some(reading) => reading.feed(outcome),
            None => self.graph.feed(outcome),
        }
    }
}
