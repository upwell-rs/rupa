//! The [`Pool`] trait, [`Connect`], pooled connections as async executors and
//! sync pools used from async code.

use std::future::Future;
use std::ops::Deref;

#[cfg(feature = "sync")]
use crate::asynchronous::Blocking;
use crate::asynchronous::{Executor, Transactional, Tx, TxConnection};
use crate::config::DbConfig;
use crate::connection::DynPortal;
use crate::error::{ConnectError, TxError};
use crate::exec::{Awaited, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::pool::{PoolStatus, Pooled};
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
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
