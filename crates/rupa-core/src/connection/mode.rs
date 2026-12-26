//! How the engines of one mode are connections: what
//! [`Connection`](super::Connection) asks of `Immediate` and `Awaited`.

#[cfg(feature = "async")]
use std::convert::Infallible;
use std::future::Future;
#[cfg(feature = "sync")]
use std::future::ready;

#[cfg(feature = "async")]
use crate::asynchronous;
use crate::dialect::Dialect;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::graph::{self, Script};
use crate::exec::{ExecError, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
#[cfg(feature = "sync")]
use crate::sync;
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

#[cfg(feature = "sync")]
impl Token for Immediate {
    type Now = ();
}

#[cfg(feature = "async")]
impl Token for Awaited {
    type Now = Infallible;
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

#[cfg(feature = "sync")]
impl<E: sync::Transactional + ?Sized> Mode<E> for Immediate {
    type Dialect = E::Dialect;
    type Error = E::Error;
    type Tx<'a>
        = E::Tx<'a>
    where
        E: 'a;

    fn run_statement(
        engine: &E,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
        ready(engine.execute(statement, expect))
    }

    fn run_bound(
        engine: &E,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
        ready(engine.execute_bound(bound, expect))
    }

    fn complete<R: QueryResult + Send>(
        engine: &E,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, E::Error>> + Send {
        ready(sync::Executor::run(engine, query))
    }

    fn complete_now<R: QueryResult>(engine: &E, query: Query<R>, (): ()) -> Result<R, E::Error> {
        sync::Executor::run(engine, query)
    }

    fn run_script(
        engine: &E,
        script: &mut (dyn Script + Send),
    ) -> impl Future<Output = Result<(), E::Error>> + Send {
        ready(graph::sync::run_atomically(script, engine))
    }

    fn begin_tx(
        engine: &E,
        options: TxOptions,
    ) -> impl Future<Output = Result<E::Tx<'_>, E::Error>> + Send {
        ready(engine.begin_with(options))
    }

    fn sync_portal(engine: &E) -> Option<&dyn DynPortal<Immediate>> {
        engine.portal()
    }

    #[cfg(feature = "async")]
    fn async_portal(_: &E) -> Option<&dyn DynPortal<Awaited>> {
        None
    }
}

#[cfg(feature = "async")]
impl<E: asynchronous::Transactional + ?Sized> Mode<E> for Awaited {
    type Dialect = <E as asynchronous::Executor>::Dialect;
    type Error = <E as asynchronous::Executor>::Error;
    type Tx<'a>
        = E::Tx<'a>
    where
        E: 'a;

    fn run_statement(
        engine: &E,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        asynchronous::Executor::execute(engine, statement, expect)
    }

    fn run_bound(
        engine: &E,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        asynchronous::Executor::execute_bound(engine, bound, expect)
    }

    fn complete<R: QueryResult + Send>(
        engine: &E,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send {
        asynchronous::Executor::run(engine, query)
    }

    #[cfg(feature = "sync")]
    fn complete_now<R: QueryResult>(_: &E, _: Query<R>, now: Infallible) -> Result<R, Self::Error> {
        match now {}
    }

    fn run_script(
        engine: &E,
        script: &mut (dyn Script + Send),
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        graph::asynchronous::run_atomically(script, engine)
    }

    fn begin_tx(
        engine: &E,
        options: TxOptions,
    ) -> impl Future<Output = Result<E::Tx<'_>, Self::Error>> + Send {
        asynchronous::Transactional::begin_with(engine, options)
    }

    #[cfg(feature = "sync")]
    fn sync_portal(_: &E) -> Option<&dyn DynPortal<Immediate>> {
        None
    }

    fn async_portal(engine: &E) -> Option<&dyn DynPortal<Awaited>> {
        asynchronous::Executor::portal(engine)
    }
}
