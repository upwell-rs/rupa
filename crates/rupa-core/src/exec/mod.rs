//! Executor traits. Building a query never does IO; an executor takes a built
//! [`Query<R>`](crate::query::Query) and produces `R`.
//!
//! Drivers implement one method, `execute`, which runs a statement through
//! `&self` and returns an [`Outcome`], and name their [`Engine::Completion`].
//! A driver whose native API needs exclusive access serializes inside its
//! executor; one whose client is shareable needs nothing. Queries run with
//! [`Query::execute`](crate::query::Query::execute), which decodes the
//! outcome into `R`:
//! `query.execute(&conn)?` on a sync engine,
//! `query.execute(&conn).await?` on an async one.
//!
//! Executors are forwarded through `&`, `&mut`, `Box`, `Rc` and `Arc`, so
//! each of those is an executor, and a [`Connection`](crate::connection::Connection),
//! whenever what it wraps is.
//!
//! [`Executor`] and the async `AsyncExecutor` are generic-friendly but not
//! dyn-compatible (the async methods return `impl Future`).
//! For executors chosen at run time, see [`crate::erased`].

#[cfg(feature = "async")]
mod asynchronous;
#[cfg(feature = "async")]
pub(crate) mod block;
mod engine;
mod forward;

use std::error::Error as StdError;
use std::fmt;

use crate::dialect::Dialect;
use crate::error::{DatabaseError, ErrorKind, ResultError};
use crate::ir::Statement;
use crate::query::{Expect, Output, QueryResult};
use crate::row::RowCursor;

#[cfg(feature = "async")]
pub use asynchronous::{AsyncExecutor, Awaited, Blocking, BoxFuture, complete_unboxed};
pub use engine::{Completion, Engine, Executed, Immediate, now};

/// What executing a statement produced, owned so it can cross await points.
pub enum Outcome {
    /// A row-returning statement's rows.
    Rows(Box<dyn RowCursor + Send>),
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

#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a synchronous executor",
    note = "async executors implement `AsyncExecutor`; `query.execute(&engine).await` runs on those"
)]
/// A synchronous executor: runs statements on a pool, a connection or a
/// transaction, through `&self`. Queries run on it with [`Query::execute`],
/// which returns their result.
///
/// [`Query::execute`]: crate::query::Query::execute
pub trait Executor: Engine<Completion = Immediate> {
    /// The SQL dialect statements are rendered in.
    type Dialect: Dialect;
    /// The driver's error type.
    type Error: ExecError;

    /// This executor's dialect.
    fn dialect(&self) -> &Self::Dialect;

    /// Runs one statement. `expect` says what result shape the caller
    /// wants, so drivers can stop fetching early.
    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Self::Error>;
}
