//! How the engines of one mode are connections: what
//! [`Connection`](super::Connection) asks of `Immediate` and `Awaited`.

#[cfg(feature = "async")]
mod asynchronous;
#[cfg(feature = "sync")]
mod sync;

use std::future::Future;

use crate::dialect::Dialect;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::graph::Script;
use crate::exec::{ExecError, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::tx::TxOptions;

#[cfg(doc)]
use super::Connection;
#[cfg(any(feature = "sync", feature = "async"))]
use super::DynPortal;
use super::OpenTransaction;

/// What a mode's results can be taken with, without a future: `()` for
/// `Immediate`, uninhabited for `Awaited`. Not public API.
#[doc(hidden)]
pub trait Token {
    /// `()`, or a type with no value.
    type Now;
}

/// How engines of one mode are connections. Implemented by `Immediate` for
/// transactional sync executors and by `Awaited` for transactional async
/// ones; not public API.
#[doc(hidden)]
pub trait Mode<E: ?Sized>: Token + Sized {
    /// The engine's dialect.
    type Dialect: Dialect;
    /// The engine's error type.
    type Error: ExecError;
    /// The engine's transaction.
    type Tx<'a>: OpenTransaction<Mode = Self, Dialect = Self::Dialect, Error = Self::Error>
    where
        E: 'a;

    /// [`Connection::run_statement`] on `engine`.
    fn run_statement(
        engine: &E,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send;

    /// [`Connection::run_bound`] on `engine`.
    fn run_bound(
        engine: &E,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send;

    /// [`Connection::complete`] on `engine`.
    fn complete<R: QueryResult + Send>(
        engine: &E,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send;

    /// [`Connection::complete_now`] on `engine`.
    #[cfg(feature = "sync")]
    fn complete_now<R: QueryResult>(
        engine: &E,
        query: Query<R>,
        now: Self::Now,
    ) -> Result<R, Self::Error>;

    /// [`Connection::run_script`] on `engine`.
    #[cfg(any(feature = "sync", feature = "async"))]
    fn run_script(
        engine: &E,
        script: &mut (dyn Script + Send),
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// [`Connection::begin_tx`] on `engine`.
    fn begin_tx(
        engine: &E,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send;

    /// [`Connection::sync_portal`] on `engine`.
    #[cfg(feature = "sync")]
    fn sync_portal(engine: &E) -> Option<&dyn DynPortal<Immediate>>;

    /// [`Connection::async_portal`] on `engine`.
    #[cfg(feature = "async")]
    fn async_portal(engine: &E) -> Option<&dyn DynPortal<Awaited>>;
}
