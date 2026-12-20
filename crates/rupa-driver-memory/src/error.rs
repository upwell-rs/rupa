//! The backend's error type.

use std::io;

use rupa_core::error::Shared;
use rupa_core::exec::ExecError;
use rupa_core::ir::{AggregateFn, SourceId, TableRef};
use rupa_core::sem::LikeError;
use rupa_core::{
    ConflictError, ConstraintKind, DslError, ErrorKind, ResultError, SourceError, TxError,
};

/// Everything that can go wrong evaluating a statement in memory.
///
/// `Clone` but not `PartialEq`, as [`ResultError`] is not; match on the
/// variant instead.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum MemoryError {
    /// The table was never registered.
    #[error("no such table {0:?}")]
    NoSuchTable(TableRef),
    /// The table has no such column.
    #[error("no such column `{0}`")]
    NoSuchColumn(&'static str),
    /// A column names a row source the statement doesn't have.
    #[error("no row source {}", .0.0)]
    NoSuchSource(SourceId),
    /// An insert or update would duplicate a primary key or a declared
    /// unique key.
    #[error("duplicate key in {0:?}")]
    DuplicateKey(TableRef),
    /// A write would leave a row of the table without the row its foreign
    /// key references ([`MemoryDb::foreign_keys`](crate::MemoryDb::foreign_keys)).
    #[error("foreign key violation in {0:?}")]
    ForeignKeyViolation(TableRef),
    /// One upsert statement would update the same row twice, which
    /// PostgreSQL refuses too.
    #[error("an upsert would update a row of {0:?} a second time")]
    UpdatedTwice(TableRef),
    /// An upsert that cannot run as written.
    #[error(transparent)]
    Conflict(#[from] ConflictError),
    /// A column of a table other than the row source it names; nothing was
    /// evaluated. Boxed to keep the error small.
    #[error(transparent)]
    Source(Box<SourceError>),
    /// A parameter slot without a value bound to it.
    #[error("parameter slot {} has no value bound to it", .0.0)]
    UnboundSlot(rupa_core::ir::Slot),
    /// `NULL` in a `NOT NULL` column.
    #[error("NULL in NOT NULL column `{0}`")]
    NotNull(&'static str),
    /// An aggregate's result does not fit its type: a `SUM` of integers
    /// past `i64`, or of decimals past `rust_decimal`'s range.
    #[error("`{}` overflowed its result type", function.name())]
    AggregateOverflow {
        /// The aggregate's function.
        function: AggregateFn,
    },
    /// A scalar subquery yielded more than one row, which the databases
    /// refuse too ([`ErrorKind::TooManyRows`]).
    #[error("more than one row returned by a subquery used as an expression")]
    ScalarSubqueryRows,
    /// A value has the wrong type for an operation.
    #[error("type error: {0}")]
    Type(String),
    /// The statement uses something the backend can't evaluate (raw SQL,
    /// a DSL function without `eval`, ..).
    #[error("unsupported by the memory backend: {0}")]
    Unsupported(String),
    /// A `LIKE` pattern was refused.
    #[error(transparent)]
    Like(#[from] LikeError),
    /// A DSL function failed.
    #[error(transparent)]
    Dsl(#[from] DslError),
    /// The rows did not fit the query's result type.
    #[error(transparent)]
    Result(#[from] ResultError),
    /// A timed advisory-lock wait could not start its timer thread (the
    /// OS refused one); nothing was taken. The OS error is the source,
    /// shared so that the error stays `Clone`.
    #[error("could not start the advisory-lock timer thread: {0}")]
    LockTimer(#[source] Shared<io::Error>),
    /// A write inside a read-only transaction.
    #[error("cannot write in a read-only transaction")]
    ReadOnly,
    /// The transaction API was misused.
    #[error(transparent)]
    Tx(#[from] TxError),
}

impl ExecError for MemoryError {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            MemoryError::Result(e) => Some(e),
            _ => None,
        }
    }

    /// Nothing travels over a connection, so no answer is ever lost.
    fn outcome_unknown(&self) -> bool {
        false
    }

    fn kind(&self) -> ErrorKind {
        match self {
            MemoryError::DuplicateKey(_) => ErrorKind::Constraint(ConstraintKind::Unique),
            MemoryError::ForeignKeyViolation(_) => {
                ErrorKind::Constraint(ConstraintKind::ForeignKey)
            }
            MemoryError::NotNull(_) => ErrorKind::Constraint(ConstraintKind::NotNull),
            MemoryError::ScalarSubqueryRows => ErrorKind::TooManyRows,
            MemoryError::Result(e) => e.kind(),
            MemoryError::Tx(e) => e.kind(),
            _ => ErrorKind::Other,
        }
    }
}

impl From<SourceError> for MemoryError {
    fn from(error: SourceError) -> Self {
        Self::Source(Box::new(error))
    }
}

impl From<MemoryError> for rupa_core::DatabaseError {
    fn from(e: MemoryError) -> Self {
        rupa_core::DatabaseError::new(e)
    }
}
