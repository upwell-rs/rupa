//! Executor traits. Building a query never does IO; an executor takes a built
//! [`Query<R>`](crate::query::Query) and produces `R`.
//!
//! Drivers implement one method, `execute`, which runs a statement through
//! `&self` and returns an [`Outcome`], and name their [`Engine::Mode`].
//! A driver whose native API needs exclusive access serializes inside its
//! executor; one whose client is shareable needs nothing. Queries run with
//! [`Execute::execute`] (in the prelude), which hands a buffered query to
//! the executor's `run` and decodes the outcome into `R`:
//! `query.execute(&conn)?` on a sync engine,
//! `query.execute(&conn).await?` on an async one. `run` has a default; a
//! driver may override it to decode its rows in place. References, pools,
//! transactions and `SecureTx` forward it; erased handles (`Database`,
//! `BoxExecutor`, `BoxTx`) run the default. See `sync::Executor::run`.
//!
//! The executor traits themselves are mode items: `sync::Executor` (feature
//! `sync`) and `asynchronous::Executor` (feature `async`), with the same
//! name in both modes. This module holds what the two share.
//!
//! Executors are forwarded through `&`, `&mut`, `Box`, `Rc` and `Arc`, so
//! each of those is an executor, and a [`Connection`](crate::connection::Connection),
//! whenever what it wraps is.
//!
//! Both executor traits are generic-friendly but not dyn-compatible (the
//! async methods return `impl Future`). For executors chosen at run time,
//! see the `Dyn*` and `Box*` items of the mode modules (feature `dynamic`).

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
#[cfg(all(feature = "sync", feature = "async"))]
pub(crate) mod blocking;
mod engine;
mod forward;
#[doc(hidden)]
pub mod graph;
mod step;
#[cfg(feature = "sync")]
pub(crate) mod sync;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;

use std::error::Error as StdError;
use std::fmt;

use crate::error::{DatabaseError, ErrorKind, ResultError, RowError};
use crate::query::{Output, Query, QueryResult};
use crate::row::RowCursor;

#[cfg(feature = "async")]
pub use asynchronous::{Awaited, BoxFuture};
pub use engine::{Buffered, Engine, Execute, Streamed, Streams, sealed};
pub use graph::{InsertOf, UpdateOf, Write};
pub use step::{Pending, Step};
#[cfg(feature = "sync")]
pub use sync::{Immediate, now};

/// What executing a statement produced, owned so it can cross await points.
pub enum Outcome {
    /// A row-returning statement's rows, read already: reading one fails
    /// only with a [`RowError`].
    Rows(Box<dyn RowCursor<Error = RowError> + Send>),
    /// A row-modifying statement's affected-row count.
    Affected(u64),
}

impl Outcome {
    /// Shapes the outcome into the query's result type `R`.
    pub fn decode<R: QueryResult>(self) -> Result<R, ResultError> {
        match self {
            Outcome::Rows(mut cursor) => R::from_output(Output::Rows(&mut *cursor)),
            Outcome::Affected(n) => R::from_output(Output::Affected(n)),
        }
    }

    /// Shapes the outcome of `query` into its result type `R`, with what
    /// the query knows about its result (a cursor page's sort keys, a
    /// paged query's page). A [`Paged`](crate::page::Paged) page past the
    /// end needs a second statement: see [`Query::finish`].
    pub fn decode_for<R: QueryResult>(self, query: &Query<R>) -> Result<R, ResultError> {
        match self {
            Outcome::Rows(mut cursor) => query.decode(Output::Rows(&mut *cursor)),
            Outcome::Affected(n) => query.decode(Output::Affected(n)),
        }
    }
}

impl fmt::Debug for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Rows(_) => f.write_str("Outcome::Rows(..)"),
            Outcome::Affected(n) => write!(f, "Outcome::Affected({n})"),
        }
    }
}

/// Executor error types. Every driver error can carry a [`ResultError`]
/// (wrong row count, decode failure), which callers can inspect uniformly.
pub trait ExecError: StdError + Send + Sync + 'static + From<ResultError> {
    /// The [`ResultError`] this error wraps, if it is one.
    fn result_error(&self) -> Option<&ResultError>;

    /// Whether the failed statement may or may not have taken effect: the
    /// connection failed (IO, TLS, protocol) and the database's answer was
    /// lost. An error the database reported (a deadlock, an aborted
    /// transaction), or one raised before anything was sent, is not. The
    /// advisory-lock API poisons the connection only on such errors.
    ///
    /// Defaults to `true`, the cautious answer.
    fn outcome_unknown(&self) -> bool {
        true
    }

    /// What kind of failure this is. Drivers map their own errors
    /// (SQLSTATE, engine error codes) onto [`ErrorKind`].
    ///
    /// Defaults to the [`ResultError`]'s kind, or [`ErrorKind::Other`].
    fn kind(&self) -> ErrorKind {
        self.result_error()
            .map_or(ErrorKind::Other, ResultError::kind)
    }

    /// The constraint the failed statement broke, as the database named it
    /// (PostgreSQL reports it; MySQL and SQLite do not).
    ///
    /// Defaults to `None`.
    fn constraint(&self) -> Option<&str> {
        None
    }

    /// The table the error is about, where the database reports it
    /// (PostgreSQL).
    ///
    /// Defaults to `None`.
    fn table(&self) -> Option<&str> {
        None
    }

    /// The column the error is about, where the database reports it
    /// (PostgreSQL, e.g. for a `NOT NULL` violation).
    ///
    /// Defaults to `None`.
    fn column(&self) -> Option<&str> {
        None
    }

    /// Wraps this error in the public type-erased [`DatabaseError`].
    fn into_error(self) -> DatabaseError
    where
        Self: Sized,
    {
        DatabaseError::new(self)
    }
}
