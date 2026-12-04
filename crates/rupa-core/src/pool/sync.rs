//! Sync pools: the [`Pool`] trait, [`Connect`], and pooled connections as
//! sync executors.

use std::ops::Deref;

use super::{PoolStatus, Pooled};
use crate::config::DbConfig;
use crate::connection::DynPortal;
use crate::error::{ConnectError, TxError};
use crate::exec::{Immediate, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::sync::{Executor, Transactional, Tx, TxConnection};
use crate::tx::{TxOptions, TxSlot};

/// A sync transaction that owns its pooled connection; what `begin` on a
/// [`Pool`] returns.
pub type OwnedTx<C> = Tx<Box<C>>;

/// A pool of sync connections.
///
/// Implementations hand out owned connections (`'static`), which return to
/// the pool when dropped. Pool failures (e.g. a timeout waiting for a
/// connection) are reported as the connection's error type. A pool is an
/// executor itself, implemented with [`pool_executor!`](crate::pool_executor):
/// each statement runs on a connection checked out for it, and `begin` opens
/// an [`OwnedTx`].
pub trait Pool: Transactional<Error: From<TxError>> + Send + Sync + 'static {
    /// A pooled connection; usually [`Pooled`]`<the pool's guard>`.
    type Conn: TxConnection<Dialect = Self::Dialect, Error = Self::Error>
        + Transactional
        + Sync
        + 'static;

    /// Checks a connection out, waiting up to the pool's acquire timeout.
    fn get(&self) -> Result<Self::Conn, Self::Error>;

    /// The pool's current occupancy.
    fn status(&self) -> PoolStatus;
}

/// Runs `statement` on a connection checked out of `pool`; how a pool is an
/// executor. Not public API.
#[doc(hidden)]
pub fn execute<P: Pool>(
    pool: &P,
    statement: &Statement,
    expect: Expect,
) -> Result<Outcome, P::Error> {
    pool.get()?.execute(statement, expect)
}

/// [`Executor::execute_bound`] on a connection checked out of `pool`: what
/// the pools' `execute_bound` does; not public API.
#[doc(hidden)]
pub fn execute_bound<P: Pool>(
    pool: &P,
    bound: Bound<'_>,
    expect: Expect,
) -> Result<Outcome, P::Error> {
    pool.get()?.execute_bound(bound, expect)
}

/// Runs `query` on a connection checked out of `pool`, which runs its
/// second statement too, if it has one. Not public API.
#[doc(hidden)]
pub fn run<P: Pool, R: QueryResult>(pool: &P, query: Query<R>) -> Result<R, P::Error> {
    query.ensure_runnable()?;

    pool.get()?.run(query)
}

/// Opens a transaction that owns a connection checked out of `pool`. Not
/// public API.
#[doc(hidden)]
pub fn begin<P: Pool>(pool: &P, options: TxOptions) -> Result<OwnedTx<P::Conn>, P::Error> {
    Tx::begin(Box::new(pool.get()?), options)
}

/// A sync pool that opens itself, and single connections outside itself,
/// from a [`DbConfig`].
///
/// A single connection serves work that must not share the pool's
/// connections or credentials, such as a migration run. It is opened with
/// the same driver options, TLS and URL handling as the pool's own.
pub trait Connect: Clone + Send + Sync + Sized + 'static {
    /// A connection opened outside the pool.
    type Connection: Send + 'static;

    /// Opens the pool `config` describes.
    fn connect(config: &DbConfig) -> Result<Self, ConnectError>;

    /// Opens one connection outside any pool, as the pool would.
    fn connect_one(config: &DbConfig) -> Result<Self::Connection, ConnectError>;
}

impl<G: Deref<Target: Executor>> Executor for Pooled<G> {
    type Dialect = <G::Target as Executor>::Dialect;
    type Error = <G::Target as Executor>::Error;

    fn dialect(&self) -> &Self::Dialect {
        self.0.dialect()
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Self::Error> {
        self.0.execute(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, Self::Error> {
        self.0.execute_bound(bound, expect)
    }

    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, Self::Error> {
        self.0.run(query)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.0.portal()
    }
}

impl<G: Deref<Target: TxConnection> + Send> TxConnection for Pooled<G> {
    fn control(&self, statement: TxStatement) -> Result<(), Self::Error> {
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

    fn clean(&self) -> Result<(), Self::Error> {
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

    fn begin_with(&self, options: TxOptions) -> Result<Tx<&Self>, Self::Error> {
        Tx::begin(self, options)
    }
}
