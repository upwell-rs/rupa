//! Async executors and transactions chosen at run time.

use std::fmt;
use std::future::Future;

use crate::dialect::{Dialect, DialectId, DynDialect};
use crate::error::DatabaseError;
use crate::exec::{AsyncExecutor, Awaited, BoxFuture, Engine, Outcome};
use crate::ir::Statement;
use crate::query::Expect;
use crate::tx::{AsyncTransaction, AsyncTransactional, TxOptions};

/// Dyn-compatible form of a transactional [`AsyncExecutor`]; implemented for
/// every one.
pub trait DynAsyncExecutor: Send + Sync {
    /// The executor's dialect.
    fn dialect_id(&self) -> DialectId;
    /// [`AsyncExecutor::execute`].
    fn execute_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>>;
    /// [`AsyncTransactional::begin_with`].
    fn begin_dyn(&self, options: TxOptions)
    -> BoxFuture<'_, Result<BoxAsyncTx<'_>, DatabaseError>>;
}

impl<E: AsyncTransactional + Sync> DynAsyncExecutor for E {
    fn dialect_id(&self) -> DialectId {
        self.dialect().id()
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

    fn begin_dyn(
        &self,
        options: TxOptions,
    ) -> BoxFuture<'_, Result<BoxAsyncTx<'_>, DatabaseError>> {
        Box::pin(async move {
            let tx = self.begin_with(options).await.map_err(DatabaseError::new)?;
            Ok(BoxAsyncTx::new(tx))
        })
    }
}

/// Dyn-compatible form of an open [`AsyncTransaction`]; implemented for every
/// one.
pub trait DynAsyncTransaction<'t>: DynAsyncExecutor + 't {
    /// [`AsyncTransaction::commit`].
    fn commit_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>>;
    /// [`AsyncTransaction::rollback`].
    fn rollback_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>>;
}

impl<'t, T: AsyncTransaction + AsyncTransactional + Sync + 't> DynAsyncTransaction<'t> for T {
    fn commit_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>> {
        Box::pin(async move { (*self).commit().await.map_err(DatabaseError::new) })
    }

    fn rollback_dyn(self: Box<Self>) -> BoxFuture<'t, Result<(), DatabaseError>> {
        Box::pin(async move { (*self).rollback().await.map_err(DatabaseError::new) })
    }
}

/// An async, transactional executor chosen at run time.
pub struct BoxAsyncExecutor {
    inner: Box<dyn DynAsyncExecutor>,
    dialect: DynDialect,
}

impl BoxAsyncExecutor {
    /// Erases `executor`.
    pub fn new(executor: impl AsyncTransactional + Sync + 'static) -> Self {
        Self::from_box(Box::new(executor))
    }

    /// Wraps an already boxed executor.
    pub fn from_box(inner: Box<dyn DynAsyncExecutor>) -> Self {
        let dialect = DynDialect::new(inner.dialect_id());
        Self { inner, dialect }
    }
}

impl fmt::Debug for BoxAsyncExecutor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxAsyncExecutor")
            .field("dialect", &self.dialect)
            .finish_non_exhaustive()
    }
}

impl Engine for BoxAsyncExecutor {
    type Completion = Awaited;
}

impl AsyncExecutor for BoxAsyncExecutor {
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
}

impl AsyncTransactional for BoxAsyncExecutor {
    type Tx<'t> = BoxAsyncTx<'t>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<BoxAsyncTx<'_>, DatabaseError>> + Send {
        self.inner.begin_dyn(options)
    }
}

/// An async transaction (or savepoint) of a [`BoxAsyncExecutor`], or an
/// owned transaction from a pool (`BoxAsyncTx<'static>`).
///
/// Dropped while open, the wrapped transaction defers its rollback to the
/// connection as usual.
pub struct BoxAsyncTx<'t> {
    inner: Box<dyn DynAsyncTransaction<'t> + 't>,
    dialect: DynDialect,
}

impl<'t> BoxAsyncTx<'t> {
    /// Erases an open transaction.
    pub fn new(tx: impl AsyncTransaction + AsyncTransactional + Sync + 't) -> Self {
        let inner: Box<dyn DynAsyncTransaction<'t> + 't> = Box::new(tx);
        let dialect = DynDialect::new(inner.dialect_id());
        Self { inner, dialect }
    }
}

impl fmt::Debug for BoxAsyncTx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxAsyncTx")
            .field("dialect", &self.dialect)
            .finish_non_exhaustive()
    }
}

impl Engine for BoxAsyncTx<'_> {
    type Completion = Awaited;
}

impl AsyncExecutor for BoxAsyncTx<'_> {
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
}

impl<'t> AsyncTransaction for BoxAsyncTx<'t> {
    fn commit(self) -> impl Future<Output = Result<(), DatabaseError>> + Send {
        self.inner.commit_dyn()
    }

    fn rollback(self) -> impl Future<Output = Result<(), DatabaseError>> + Send {
        self.inner.rollback_dyn()
    }
}

impl AsyncTransactional for BoxAsyncTx<'_> {
    type Tx<'s>
        = BoxAsyncTx<'s>
    where
        Self: 's;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<BoxAsyncTx<'_>, DatabaseError>> + Send {
        self.inner.begin_dyn(options)
    }
}
