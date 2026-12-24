//! [`Write`]: a graph ready to run, and what running it gives back.

use std::fmt;

use super::Graph;
use crate::error::ResultError;
use crate::value::Value;

/// A write of a model with every nested row that opted in, all or nothing.
/// It runs with [`execute`](crate::exec::Execute::execute), as a query does,
/// on anything that opens transactions (its mode's `Transactional`): a
/// connection, a pool, an open transaction or `Database`.
///
/// A write of several statements runs in a transaction of its own, on one
/// connection. In an open transaction that is a savepoint, so a write that
/// failed leaves the transaction usable. A write of one statement runs as it
/// is: inside a transaction, PostgreSQL aborts that transaction when the
/// statement fails, as for any other statement.
///
/// So what one statement changed is not rolled back when the write fails
/// after it, which takes an entity that does not match its table:
///
/// - an insert has stored its row when the key it gets back turns out to be
///   `NULL` or not readable as the entity's id type;
/// - an update has changed every row it matched when it fails with
///   [`ResultError::TooManyRows`], because the `#[id]` columns are not unique
///   in the database.
#[must_use = "a write does nothing until it is executed"]
pub struct Write<R> {
    pub(super) graph: Graph,
    #[cfg_attr(
        not(any(feature = "sync", feature = "async")),
        expect(dead_code, reason = "only an execution mode reads the result")
    )]
    read: fn(Vec<Value>) -> Result<R, ResultError>,
}

impl<R> Write<R> {
    /// A write that runs `graph` and makes its result of what the graph
    /// yields, with `read`.
    pub(crate) fn new(graph: Graph, read: fn(Vec<Value>) -> Result<R, ResultError>) -> Self {
        Self { graph, read }
    }

    /// The result, once the graph has run to its end.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(super) fn finish(self) -> Result<R, ResultError> {
        (self.read)(self.graph.finish()?)
    }
}

impl<R> fmt::Debug for Write<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Write")
            .field("graph", &self.graph)
            .finish_non_exhaustive()
    }
}
