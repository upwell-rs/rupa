//! Sync executors and transactions chosen at run time.

use std::fmt;
use std::num::NonZeroUsize;

use crate::connection::DynPortal;
use crate::dialect::{Dialect, DialectId, DynDialect};
use crate::error::{DatabaseError, ResultError, TxError};
use crate::exec::{Engine, Immediate, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::RowCursor;
use crate::sync::{Executor, Portal, Transaction, Transactional};
use crate::tx::TxOptions;

/// Dyn-compatible form of a transactional [`Executor`]; implemented for every
/// one.
pub trait DynExecutor: Send + Sync {
    /// The executor's dialect.
    fn dialect_id(&self) -> DialectId;
    /// [`Executor::execute`].
    fn execute_dyn(&self, statement: &Statement, expect: Expect) -> Result<Outcome, DatabaseError>;
    /// [`Executor::execute_bound`]. The default binds the values into a
    /// copy of the statement and runs it with
    /// [`execute_dyn`](Self::execute_dyn).
    fn execute_bound_dyn(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        let statement = bound.to_statement().map_err(ResultError::from)?;

        self.execute_dyn(&statement, expect)
    }
    /// [`Executor::portal`].
    fn portal_dyn(&self) -> Option<&dyn DynPortal<Immediate>>;
    /// [`Transactional::begin_with`].
    fn begin_dyn(&self, options: TxOptions) -> Result<BoxTx<'_>, DatabaseError>;
}

impl<E: Transactional + Send + Sync> DynExecutor for E {
    fn dialect_id(&self) -> DialectId {
        self.dialect().id()
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.portal()
    }

    fn execute_dyn(&self, statement: &Statement, expect: Expect) -> Result<Outcome, DatabaseError> {
        self.execute(statement, expect).map_err(DatabaseError::new)
    }

    fn execute_bound_dyn(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.execute_bound(bound, expect)
            .map_err(DatabaseError::new)
    }

    fn begin_dyn(&self, options: TxOptions) -> Result<BoxTx<'_>, DatabaseError> {
        Ok(BoxTx::new(
            self.begin_with(options).map_err(DatabaseError::new)?,
        ))
    }
}

/// Dyn-compatible form of an open [`Transaction`]; implemented for every one.
pub trait DynTransaction<'t>: DynExecutor + 't {
    /// [`Transaction::commit`].
    fn commit_dyn(self: Box<Self>) -> Result<(), DatabaseError>;
    /// [`Transaction::rollback`].
    fn rollback_dyn(self: Box<Self>) -> Result<(), DatabaseError>;
}

impl<'t, T: Transaction + Transactional + Send + Sync + 't> DynTransaction<'t> for T {
    fn commit_dyn(self: Box<Self>) -> Result<(), DatabaseError> {
        (*self).commit().map_err(DatabaseError::new)
    }

    fn rollback_dyn(self: Box<Self>) -> Result<(), DatabaseError> {
        (*self).rollback().map_err(DatabaseError::new)
    }
}

/// A sync, transactional executor chosen at run time.
pub struct BoxExecutor {
    inner: Box<dyn DynExecutor>,
    dialect: DynDialect,
}

impl BoxExecutor {
    /// Erases `executor`.
    pub fn new(executor: impl Transactional + Send + Sync + 'static) -> Self {
        Self::from_box(Box::new(executor))
    }

    /// Wraps an already boxed executor.
    pub fn from_box(inner: Box<dyn DynExecutor>) -> Self {
        let dialect = DynDialect::new(inner.dialect_id());
        Self { inner, dialect }
    }
}

impl fmt::Debug for BoxExecutor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxExecutor")
            .field("dialect", &self.dialect)
            .finish_non_exhaustive()
    }
}

impl Engine for BoxExecutor {
    type Mode = Immediate;
}

impl Executor for BoxExecutor {
    type Dialect = DynDialect;
    type Error = DatabaseError;

    fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, DatabaseError> {
        self.inner.execute_dyn(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, DatabaseError> {
        self.inner.execute_bound_dyn(bound, expect)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.inner.portal_dyn()
    }
}

impl Transactional for BoxExecutor {
    type Tx<'t> = BoxTx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<BoxTx<'_>, DatabaseError> {
        self.inner.begin_dyn(options)
    }
}

/// A sync transaction (or savepoint) of a [`BoxExecutor`]. Rolled back when
/// dropped, by the wrapped transaction's own `Drop`.
pub struct BoxTx<'t> {
    inner: Box<dyn DynTransaction<'t> + 't>,
    dialect: DynDialect,
}

impl<'t> BoxTx<'t> {
    /// Erases an open transaction.
    pub fn new(tx: impl Transaction + Transactional + Send + Sync + 't) -> Self {
        let inner: Box<dyn DynTransaction<'t> + 't> = Box::new(tx);
        let dialect = DynDialect::new(inner.dialect_id());
        Self { inner, dialect }
    }
}

impl fmt::Debug for BoxTx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxTx")
            .field("dialect", &self.dialect)
            .finish_non_exhaustive()
    }
}

impl Engine for BoxTx<'_> {
    type Mode = Immediate;
}

impl Executor for BoxTx<'_> {
    type Dialect = DynDialect;
    type Error = DatabaseError;

    fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, DatabaseError> {
        self.inner.execute_dyn(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, DatabaseError> {
        self.inner.execute_bound_dyn(bound, expect)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.inner.portal_dyn()
    }
}

impl Transaction for BoxTx<'_> {
    fn commit(self) -> Result<(), DatabaseError> {
        self.inner.commit_dyn()
    }

    fn rollback(self) -> Result<(), DatabaseError> {
        self.inner.rollback_dyn()
    }
}

impl Transactional for BoxTx<'_> {
    type Tx<'s>
        = BoxTx<'s>
    where
        Self: 's;

    fn begin_with(&self, options: TxOptions) -> Result<BoxTx<'_>, DatabaseError> {
        self.inner.begin_dyn(options)
    }
}

/// Streams through the executor it erases, a pool included, with a boxed
/// cursor: the one allocation erasing a streamed result needs. One that
/// doesn't stream fails with [`TxError::CannotStream`].
impl Portal for BoxExecutor {
    type Cursor<'c>
        = Box<dyn RowCursor<Error = DatabaseError> + 'c>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, DatabaseError> {
        self.inner
            .portal_dyn()
            .ok_or(TxError::CannotStream)?
            .cursor_dyn(statement, expect, batch)
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, DatabaseError> {
        self.inner
            .portal_dyn()
            .ok_or(TxError::CannotStream)?
            .snapshot_cursor_dyn(statement, expect, batch)
    }
}

/// Streams through the transaction it erases, with a boxed cursor: the one
/// allocation erasing a streamed result needs. A transaction that doesn't
/// stream, such as `Blocking`'s, fails with [`TxError::CannotStream`].
impl Portal for BoxTx<'_> {
    type Cursor<'c>
        = Box<dyn RowCursor<Error = DatabaseError> + 'c>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, DatabaseError> {
        self.inner
            .portal_dyn()
            .ok_or(TxError::CannotStream)?
            .cursor_dyn(statement, expect, batch)
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, DatabaseError> {
        self.inner
            .portal_dyn()
            .ok_or(TxError::CannotStream)?
            .snapshot_cursor_dyn(statement, expect, batch)
    }
}
