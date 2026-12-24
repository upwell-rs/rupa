//! Async pools: the [`Pool`] trait, [`Connect`], pooled connections as async
//! executors, sync pools used from async code, and one connection as a pool.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::ops::Deref;
use std::sync::Arc;

use super::{PoolStatus, Pooled};
#[cfg(feature = "sync")]
use crate::asynchronous::Blocking;
use crate::asynchronous::{Executor, PoolCursor, Portal, Transactional, Tx, TxConnection};
use crate::config::DbConfig;
use crate::connection::{DynConnection, DynPortal};
use crate::dialect::Dialect as _;
use crate::error::{ConnectError, DatabaseError, TxError};
use crate::exec::{Awaited, BoxFuture, ExecError, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::observe::Work;
use crate::portal::Parts;
use crate::portal::checkout::lent::LentCursor;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::sync::Pool as SyncPool;
use crate::tx::{TxOptions, TxSlot};

/// An async transaction that owns its pooled connection; what `begin` on a
/// [`Pool`] returns.
pub type OwnedTx<C> = Tx<Box<C>>;

/// A pool of async connections; see `sync::Pool`. It is an async executor
/// itself, implemented with [`pool_executor!`](crate::pool_executor).
pub trait Pool: Transactional<Error: From<TxError>> + 'static {
    /// A pooled connection; usually [`Pooled`]`<the pool's guard>`.
    type Conn: TxConnection<Dialect = Self::Dialect, Error = Self::Error> + Transactional + 'static;

    /// Checks a connection out, waiting up to the pool's acquire timeout.
    fn get(&self) -> impl Future<Output = Result<Self::Conn, Self::Error>> + Send;

    /// The pool's current occupancy.
    fn status(&self) -> PoolStatus;
}

/// Runs `statement` on a connection checked out of `pool`. Not public API.
#[doc(hidden)]
pub async fn execute_async<P: Pool>(
    pool: &P,
    statement: &Statement,
    expect: Expect,
) -> Result<Outcome, P::Error> {
    pool.get().await?.execute(statement, expect).await
}

/// [`Executor::execute_bound`] on a connection checked out of `pool`: what
/// the pools' `execute_bound` does; not public API.
#[doc(hidden)]
pub async fn execute_bound_async<P: Pool>(
    pool: &P,
    bound: Bound<'_>,
    expect: Expect,
) -> Result<Outcome, P::Error> {
    pool.get().await?.execute_bound(bound, expect).await
}

/// Runs `query` on a connection checked out of `pool`, which runs its
/// second statement too, if it has one. Not public API.
#[doc(hidden)]
pub async fn run_async<P: Pool, R: QueryResult + Send>(
    pool: &P,
    query: Query<R>,
) -> Result<R, P::Error> {
    query.ensure_runnable()?;

    pool.get().await?.run(query).await
}

/// Opens a transaction that owns a connection checked out of `pool`. Not
/// public API.
#[doc(hidden)]
pub async fn begin_async<P: Pool>(
    pool: &P,
    options: TxOptions,
) -> Result<OwnedTx<P::Conn>, P::Error> {
    Tx::begin(Box::new(pool.get().await?), options).await
}

/// An async pool that opens itself, and single connections outside itself,
/// from a [`DbConfig`]; see `sync::Connect`.
pub trait Connect: Clone + Send + Sync + Sized + 'static {
    /// A connection opened outside the pool.
    type Connection: Send + 'static;

    /// Opens the pool `config` describes.
    fn connect(config: &DbConfig) -> impl Future<Output = Result<Self, ConnectError>> + Send;

    /// Opens one connection outside any pool, as the pool would.
    fn connect_one(
        config: &DbConfig,
    ) -> impl Future<Output = Result<Self::Connection, ConnectError>> + Send;
}

/// A sync pool used from async code; see the [module docs](crate::pool).
#[cfg(feature = "sync")]
impl<P: SyncPool> Pool for Blocking<P> {
    type Conn = Blocking<P::Conn>;

    fn get(&self) -> impl Future<Output = Result<Blocking<P::Conn>, P::Error>> + Send {
        std::future::ready(self.0.get().map(Blocking))
    }

    fn status(&self) -> PoolStatus {
        self.0.status()
    }
}

impl<G: Deref<Target: Executor> + Send + Sync> Executor for Pooled<G> {
    type Dialect = <G::Target as Executor>::Dialect;
    type Error = <G::Target as Executor>::Error;

    fn dialect(&self) -> &Self::Dialect {
        self.0.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        self.0.execute(statement, expect)
    }

    fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        self.0.execute_bound(bound, expect)
    }

    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send {
        self.0.run(query)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.0.portal()
    }
}

impl<G: Deref<Target: TxConnection> + Send + Sync> TxConnection for Pooled<G> {
    fn control(
        &self,
        statement: TxStatement,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.0.control(statement)
    }

    fn defer_rollback(&self, depth: u32) {
        self.0.defer_rollback(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.0.defer_unlock(key);
    }

    fn poison(&self) {
        self.0.poison();
    }

    fn is_dirty(&self) -> bool {
        self.0.is_dirty()
    }

    fn owes_lock_release(&self) -> bool {
        self.0.owes_lock_release()
    }

    fn holds_session_state(&self) -> bool {
        self.0.holds_session_state()
    }

    fn clean(&self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.0.clean()
    }

    fn slot(&self) -> &TxSlot {
        self.0.slot()
    }
}

impl<G: Deref<Target: TxConnection> + Send + Sync> Transactional for Pooled<G> {
    type Tx<'t>
        = Tx<&'t Self>
    where
        Self: 't;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Tx<&Self>, Self::Error>> + Send {
        Tx::begin(self, options)
    }
}

/// One async connection as a [`Pool`] of size one: `get` waits until
/// the previous user dropped it.
///
/// For backends where a pool makes no sense (the in-memory database), for
/// tests, or to share one connection that has no `&self` API of its own: a
/// transaction holds the connection until it ends, so nothing else runs
/// inside it.
///
/// Unlike a real pool it cannot replace its connection. Once the connection
/// is [poisoned](TxConnection::poison) (an advisory-lock
/// operation or transaction-control statement with an unknown outcome),
/// every later `get()` fails with
/// [`TxError::Poisoned`](crate::error::TxError::Poisoned): build a new
/// `SingleConnection` on a fresh connection.
///
/// It streams when its connection does, on the concrete type and behind
/// `&dyn` (a `Database::single`, a repository trait object) alike. A
/// stream holds the connection until it is dropped, as a pool's stream
/// holds its checkout, so every other statement, transaction and stream
/// waits for it, as they wait for a transaction: nothing fails with
/// `Busy`. Don't run a statement on it in the task that holds the stream
/// open; drop the stream first.
pub struct SingleConnection<E: Executor> {
    shared: Shared<E>,
    streams: bool,
}

/// The connection a [`SingleConnection`] shares: what it checks out, and
/// the [`DynPortal`] it lends when its connection streams.
struct Shared<E: Executor> {
    conn: Arc<futures_util::lock::Mutex<E>>,
    dialect: E::Dialect,
}

impl<E: Executor> SingleConnection<E>
where
    E::Dialect: Clone,
{
    /// Wraps `executor`. It streams behind `&dyn` when `executor` lends a
    /// portal ([`Executor::portal`]) now.
    pub fn new(executor: E) -> Self {
        let dialect = executor.dialect().clone();
        let streams = executor.portal().is_some();

        Self {
            shared: Shared {
                conn: Arc::new(futures_util::lock::Mutex::new(executor)),
                dialect,
            },
            streams,
        }
    }
}

impl<E: TxConnection> Shared<E> {
    /// Waits for the connection and cleans it.
    async fn get(&self) -> Result<Pooled<futures_util::lock::OwnedMutexGuard<E>>, E::Error> {
        Work::Checkout(self.dialect.id())
            .awaited(async {
                let conn = self.conn.clone().lock_owned().await;

                conn.clean().await?;

                Ok(Pooled(conn))
            })
            .await
    }
}

impl<E: Executor> fmt::Debug for SingleConnection<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingleConnection")
            .field("dialect", &self.shared.dialect)
            .finish_non_exhaustive()
    }
}

crate::pool_executor!(
    @async
    [E: TxConnection + Sync + 'static]
    SingleConnection<E>,
    |pool| &pool.shared.dialect,
    {
        fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
            if self.streams {
                Some(&self.shared)
            } else {
                None
            }
        }
    }
);

impl<E> Pool for SingleConnection<E>
where
    E: TxConnection + Sync + 'static,
{
    type Conn = Pooled<futures_util::lock::OwnedMutexGuard<E>>;

    fn get(&self) -> impl Future<Output = Result<Self::Conn, E::Error>> + Send {
        self.shared.get()
    }

    fn status(&self) -> PoolStatus {
        PoolStatus {
            max_size: 1,
            size: 1,
            idle: u32::from(self.shared.conn.try_lock().is_some()),
        }
    }
}

impl<E> Portal for SingleConnection<E>
where
    E: TxConnection + Portal + Sync + 'static,
{
    type Cursor<'c>
        = PoolCursor<'c, Self>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, E::Error> {
        Ok(PoolCursor::new(self, statement, expect, batch))
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, E::Error> {
        Ok(PoolCursor::new(self, statement, expect, batch).in_snapshot())
    }
}

/// Runs a statement on the shared connection, waiting for it.
impl<E> DynConnection<Awaited> for Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;

            conn.execute(statement, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;

            conn.execute_bound(bound, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

/// Streams on the shared connection's own portal: the cursor waits for the
/// connection on its first poll and holds it until it is dropped.
impl<E> DynPortal<Awaited> for Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        Ok(self.lend(Parts {
            statement,
            expect,
            batch,
            snapshot: false,
        }))
    }

    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        Ok(self.lend(Parts {
            statement,
            expect,
            batch,
            snapshot: true,
        }))
    }
}

impl<E> Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    /// A cursor that waits for the connection on its first poll and opens
    /// `parts` on it.
    fn lend(&self, parts: Parts) -> Box<dyn AsyncRowCursor<Error = DatabaseError> + '_> {
        let checkout = async { self.get().await.map_err(ExecError::into_error) };

        Box::new(LentCursor::new(checkout, parts))
    }
}
