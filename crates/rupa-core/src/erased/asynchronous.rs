//! Async executors and transactions chosen at run time.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;

use crate::asynchronous::{Executor, Portal, Transaction, Transactional};
use crate::connection::DynPortal;
use crate::dialect::{Dialect, DialectId, DynDialect};
use crate::error::{DatabaseError, ResultError, TxError};
use crate::exec::{Awaited, BoxFuture, Engine, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::AsyncRowCursor;
use crate::tx::TxOptions;

/// Dyn-compatible form of a transactional async [`Executor`]; implemented
/// for every one.
pub trait DynExecutor: Send + Sync {
    /// The executor's dialect.
    fn dialect_id(&self) -> DialectId;
    /// [`Executor::execute`].
    fn execute_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>>;
    /// [`Executor::execute_bound`]. The default binds the values into a
    /// copy of the statement and runs it with
    /// [`execute_dyn`](Self::execute_dyn).
    fn execute_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            let statement = bound.to_statement().map_err(ResultError::from)?;

            self.execute_dyn(&statement, expect).await
        })
    }
    /// [`Executor::portal`].
    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>>;
    /// [`Transactional::begin_with`].
    fn begin_dyn(&self, options: TxOptions) -> BoxFuture<'_, Result<BoxTx<'_>, DatabaseError>>;
}

impl<E: Transactional + Sync> DynExecutor for E {
    fn dialect_id(&self) -> DialectId {
        self.dialect().id()
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.portal()
    }

    fn execute_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            self.execute(statement, expect)
                .await
                .map_err(DatabaseError::new)
        })
    }

    fn execute_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            self.execute_bound(bound, expect)
                .await
                .map_err(DatabaseError::new)
        })
    }

    fn begin_dyn(&self, options: TxOptions) -> BoxFuture<'_, Result<BoxTx<'_>, DatabaseError>> {
        Box::pin(async move {
            let tx = self.begin_with(options).await.map_err(DatabaseError::new)?;
            Ok(BoxTx::new(tx))
        })
    }
}

/// Dyn-compatible form of an open async [`Transaction`]; implemented for
/// every one.
pub trait DynTransaction<'t>: DynExecutor + 't {
    /// [`Transaction::commit`].
    fn commit_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>>;
    /// [`Transaction::rollback`].
    fn rollback_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>>;
}

impl<'t, T: Transaction + Transactional + Sync + 't> DynTransaction<'t> for T {
    fn commit_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>> {
        Box::pin(async move { (*self).commit().await.map_err(DatabaseError::new) })
    }

    fn rollback_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>> {
        Box::pin(async move { (*self).rollback().await.map_err(DatabaseError::new) })
    }
}

/// An async, transactional executor chosen at run time.
pub struct BoxExecutor {
    inner: Box<dyn DynExecutor>,
    dialect: DynDialect,
}

impl BoxExecutor {
    /// Erases `executor`.
    pub fn new(executor: impl Transactional + Sync + 'static) -> Self {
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
    type Mode = Awaited;
}

impl Executor for BoxExecutor {
    type Dialect = DynDialect;
    type Error = DatabaseError;

    fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    async fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.inner.execute_dyn(statement, expect).await
    }

    async fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.inner.execute_bound_dyn(bound, expect).await
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.inner.portal_dyn()
    }
}

impl Transactional for BoxExecutor {
    type Tx<'t> = BoxTx<'t>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<BoxTx<'_>, DatabaseError>> + Send {
        self.inner.begin_dyn(options)
    }
}

/// An async transaction (or savepoint) of a [`BoxExecutor`], or an
/// owned transaction from a pool (`BoxTx<'static>`).
///
/// Dropped while open, the wrapped transaction defers its rollback to the
/// connection as usual.
pub struct BoxTx<'t> {
    inner: Box<dyn DynTransaction<'t> + 't>,
    dialect: DynDialect,
}

impl<'t> BoxTx<'t> {
    /// Erases an open transaction.
    pub fn new(tx: impl Transaction + Transactional + Sync + 't) -> Self {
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
    type Mode = Awaited;
}

impl Executor for BoxTx<'_> {
    type Dialect = DynDialect;
    type Error = DatabaseError;

    fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    async fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.inner.execute_dyn(statement, expect).await
    }

    async fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.inner.execute_bound_dyn(bound, expect).await
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.inner.portal_dyn()
    }
}

impl<'t> Transaction for BoxTx<'t> {
    fn commit(self) -> impl Future<Output = Result<(), DatabaseError>> + Send {
        self.inner.commit_dyn()
    }

    fn rollback(self) -> impl Future<Output = Result<(), DatabaseError>> + Send {
        self.inner.rollback_dyn()
    }
}

impl Transactional for BoxTx<'_> {
    type Tx<'s>
        = BoxTx<'s>
    where
        Self: 's;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<BoxTx<'_>, DatabaseError>> + Send {
        self.inner.begin_dyn(options)
    }
}

/// Streams through the executor it erases, a pool included, with a boxed
/// cursor: the one allocation erasing a streamed result needs. One that
/// doesn't stream, such as `Blocking`, fails with [`TxError::CannotStream`].
impl Portal for BoxExecutor {
    type Cursor<'c>
        = Box<dyn AsyncRowCursor<Error = DatabaseError> + 'c>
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
        = Box<dyn AsyncRowCursor<Error = DatabaseError> + 'c>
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
