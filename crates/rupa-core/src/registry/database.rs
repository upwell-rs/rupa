//! [`Database`]: a type-erased, cheaply cloneable async pool.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::Arc;

#[cfg(feature = "sync")]
use crate::asynchronous::Blocking;
use crate::asynchronous::{
    BoxExecutor, BoxTx, Executor, Pool, Portal, SingleConnection, Transactional, TxConnection,
};
use crate::connection::DynPortal;
use crate::dialect::{Dialect, DynDialect};
use crate::error::{DatabaseError, TxError};
use crate::exec::{Awaited, BoxFuture, Engine, ExecError, Outcome};
use crate::ir::Statement;
use crate::pool::PoolStatus;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::sync::TxConnection as SyncTxConnection;
use crate::tx::TxOptions;

/// A pool behind a dyn-compatible interface; implemented for every async
/// [`Pool`].
trait DynPool: Send + Sync {
    fn status(&self) -> PoolStatus;
    fn get_dyn(&self) -> BoxFuture<'_, Result<BoxExecutor, DatabaseError>>;
    fn execute_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>>;
    fn execute_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>>;
    fn begin_dyn(&self, options: TxOptions)
    -> BoxFuture<'_, Result<BoxTx<'static>, DatabaseError>>;
    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>>;
}

impl<P> DynPool for P
where
    P: Pool,
    for<'t> P::Tx<'t>: 'static,
{
    fn status(&self) -> PoolStatus {
        Pool::status(self)
    }

    fn get_dyn(&self) -> BoxFuture<'_, Result<BoxExecutor, DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;
            Ok(BoxExecutor::new(conn))
        })
    }

    fn execute_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            Executor::execute(self, statement, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn execute_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            Executor::execute_bound(self, bound, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn begin_dyn(
        &self,
        options: TxOptions,
    ) -> BoxFuture<'_, Result<BoxTx<'static>, DatabaseError>> {
        Box::pin(async move {
            let tx = Transactional::begin_with(self, options)
                .await
                .map_err(ExecError::into_error)?;
            Ok(BoxTx::new(tx))
        })
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        Executor::portal(self)
    }
}

/// A database chosen at run time: a type-erased async connection pool.
///
/// Cloning is cheap and shares the pool. It is a
/// [`Connection`](crate::connection::Connection), like the pool it erases:
///
/// ```ignore
/// let db = rupa::connect(&DbConfig::new("sqlite://app.db")).await?;
///
/// // One pooled connection per call.
/// let users = UserRepositoryRepo::new(&db);
///
/// // A unit of work: an owned ('static) transaction on one connection.
/// let tx = users.open_tx(None).await?;
/// tx.rename(id, "x").await?;
/// tx.commit().await?;
/// ```
#[derive(Clone)]
pub struct Database {
    pool: Arc<dyn DynPool>,
    dialect: DynDialect,
}

impl Database {
    /// Erases an async pool. Its transactions own their connection, and are
    /// opened by its own `begin_with`, so a pool's transaction policy is kept.
    pub fn new<P>(pool: P) -> Self
    where
        P: Pool,
        for<'t> P::Tx<'t>: 'static,
    {
        let dialect = DynDialect::new(pool.dialect().id());
        Self {
            pool: Arc::new(pool),
            dialect,
        }
    }

    /// One async connection, shared: callers take turns (see
    /// [`SingleConnection`]).
    pub fn single<E>(executor: E) -> Self
    where
        E: TxConnection + Sync + 'static,
        E::Dialect: Clone,
    {
        Self::new(SingleConnection::new(executor))
    }

    /// One sync connection, shared, driven through [`Blocking`].
    #[cfg(feature = "sync")]
    pub fn single_blocking<E>(executor: E) -> Self
    where
        E: SyncTxConnection + Sync + 'static,
        E::Dialect: Clone,
    {
        Self::single(Blocking(executor))
    }

    /// The database's dialect, for runtime capability checks.
    pub fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    /// The pool's current occupancy.
    pub fn status(&self) -> PoolStatus {
        self.pool.status()
    }

    /// Checks a connection out of the pool. It returns when dropped.
    pub async fn get(&self) -> Result<BoxExecutor, DatabaseError> {
        self.pool.get_dyn().await
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database")
            .field("dialect", &self.dialect.id())
            .field("status", &self.status())
            .finish()
    }
}

impl Engine for Database {
    type Mode = Awaited;
}

/// Each statement runs on a connection checked out for it, inside one boxed
/// future of the erased pool.
impl Executor for Database {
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
        self.pool.execute_dyn(statement, expect).await
    }

    async fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.pool.execute_bound_dyn(bound, expect).await
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.pool.portal_dyn()
    }
}

/// A transaction owns its pooled connection, so it is `'static` (e.g. for a
/// request scope). Dropped while open, it is rolled back before the
/// connection is reused.
impl Transactional for Database {
    type Tx<'t> = BoxTx<'static>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<BoxTx<'static>, DatabaseError>> + Send {
        self.pool.begin_dyn(options)
    }
}

/// A streamed result checks a connection out of the erased pool and holds
/// it until it is dropped, read through a boxed cursor; on
/// [`single`](Database::single), the stream holds the one connection, and
/// other statements wait for it. A pool that doesn't stream (a `Blocking`
/// one, or `single_blocking`) fails with [`TxError::CannotStream`].
impl Portal for Database {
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
        self.pool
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
        self.pool
            .portal_dyn()
            .ok_or(TxError::CannotStream)?
            .snapshot_cursor_dyn(statement, expect, batch)
    }
}
