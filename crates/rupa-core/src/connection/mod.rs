//! [`Connection`]: one trait for everything a statement can run on.
//!
//! A pool, a single connection and a transaction are all connections, and so
//! is any `&`, `&mut`, `Box`, `Rc` or `Arc` of one. Code generic over
//! `C: Connection` runs a query with [`complete`](Connection::complete), a
//! rendered statement with [`run_statement`](Connection::run_statement), and
//! opens a transaction (or a savepoint, on a transaction) with
//! [`begin_tx`](Connection::begin_tx), the same way in sync and async code.
//! Repositories hold one and use nothing else.
//!
//! A transaction a connection opened is an [`OpenTransaction`] too: it
//! ends with [`end_tx`](OpenTransaction::end_tx), committed or rolled back.
//!
//! A transaction or a checked-out connection streams too: in code generic
//! over both modes it is a `PortalConnection` (feature `async`), whose
//! streamed results are `Stream`s, and behind `&dyn` a [`DynPortal`].
//!
//! These methods return a future. A sync connection (`Mode = Immediate`)
//! returns futures that are already complete, so sync code takes their
//! value with `now` and no runtime; an async one (`Mode = Awaited`) returns
//! futures to `.await`. Nothing is boxed either way.
//!
//! Drivers do not implement this trait. It follows from the mode's own
//! traits, `Executor` and `Transactional` of the `sync` or the
//! `asynchronous` module. Application code that knows its mode keeps using
//! those directly: `pool.begin()?`, `tx.commit().await?`.

mod borrowed;
mod portal;
#[cfg(feature = "async")]
mod stream;

#[cfg(feature = "async")]
use std::convert::Infallible;
use std::future::Future;
#[cfg(feature = "sync")]
use std::future::ready;

#[cfg(feature = "async")]
use crate::asynchronous;
use crate::dialect::Dialect;
use crate::error::ResultError;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
use crate::exec::{Engine, ExecError, Outcome};
use crate::ir::Statement;
use crate::key::KeyError;
use crate::prepared::{Bound, StaticQuery};
use crate::query::{Expect, Query, QueryResult};
#[cfg(feature = "sync")]
use crate::sync;
use crate::tx::TxOptions;
use crate::value::ValueRef;

pub use borrowed::{DynConnection, DynMode, RepoOn};
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use borrowed::{complete_dyn, complete_static_dyn};
#[cfg(feature = "async")]
#[doc(hidden)]
pub use borrowed::{complete_dyn_awaited, complete_static_dyn_awaited};
pub use portal::DynPortal;
#[cfg(feature = "async")]
pub use stream::PortalConnection;
#[cfg(feature = "async")]
#[doc(hidden)]
pub use stream::StreamMode;

/// Anything statements run on: a pool, a connection, a transaction, or a
/// reference or smart pointer to one.
///
/// `Mode` is `Immediate` when every future it returns is already complete,
/// and `Awaited` when they must be awaited.
pub trait Connection {
    /// `Immediate` for a sync connection, `Awaited` for an async one.
    type Mode;
    /// The SQL dialect statements are rendered in.
    type Dialect: Dialect;
    /// The connection's error type.
    type Error: ExecError;
    /// A transaction opened on this connection: one that owns a pooled
    /// connection on a pool, a savepoint on a transaction.
    type Tx<'a>: OpenTransaction<Mode = Self::Mode, Dialect = Self::Dialect, Error = Self::Error>
    where
        Self: 'a;

    /// Runs one statement. `expect` says what result shape the caller wants.
    fn run_statement(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send;

    /// Runs a statement built once with the values of one call: the
    /// executor's `execute_bound`.
    fn run_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send;

    /// Runs `query` and decodes its result: what `query.execute` does on
    /// the executor behind this connection, for code generic over
    /// `C: Connection`. It goes through the executor's own `run`
    /// (`sync::Executor::run` or `asynchronous::Executor::run`), so a driver
    /// that decodes its rows in place does so here too, behind the wrappers
    /// that forward `run`; an erased handle runs the default (see `run`).
    ///
    /// The future is `Send` in both modes, so `R` must be too; a sync
    /// connection's future is already complete (take it with `now`). Code
    /// that knows its mode runs queries with `query.execute`, which has no
    /// such bound on a sync executor.
    ///
    /// ```ignore
    /// async fn titles<C: Connection>(conn: &C) -> Result<Vec<String>, C::Error> {
    ///     let notes = conn.complete(select::<Note>().all()).await?;
    ///
    ///     Ok(notes.into_iter().map(|note| note.title).collect())
    /// }
    /// ```
    fn complete<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send;

    /// [`complete`](Connection::complete) on a sync connection, without a
    /// future and so without `R: Send`. `now` is `()` on a sync connection
    /// and uninhabited on an async one, which therefore can't be called.
    /// What sync repository methods do; not public API.
    #[doc(hidden)]
    #[cfg(feature = "sync")]
    fn complete_now<R: QueryResult>(
        &self,
        query: Query<R>,
        now: <Self::Mode as Token>::Now,
    ) -> Result<R, Self::Error>
    where
        Self::Mode: Token;

    /// Opens a transaction with `options`; on a transaction, a savepoint
    /// (whose options must be the default).
    fn begin_tx(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send;

    /// This connection as a sync [`DynPortal`] (its
    /// `sync::Executor::portal`): `Some` for a sync connection, pool or
    /// transaction, `None` for every async connection. What a sync
    /// repository trait's streamed methods read.
    #[cfg(feature = "sync")]
    fn sync_portal(&self) -> Option<&dyn DynPortal<Immediate>>;

    /// This connection as an async [`DynPortal`] (its
    /// `asynchronous::Executor::portal`): `Some` for an async connection,
    /// pool, `SingleConnection` or transaction that streams, `None` for
    /// `Blocking` and every sync connection, whose cursor is not `Send`.
    /// What an async repository trait's streamed methods read.
    #[cfg(feature = "async")]
    fn async_portal(&self) -> Option<&dyn DynPortal<Awaited>>;
}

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

impl<E> Connection for E
where
    E: Engine + ?Sized,
    <E as Engine>::Mode: Mode<E>,
{
    type Mode = <E as Engine>::Mode;
    type Dialect = <<E as Engine>::Mode as Mode<E>>::Dialect;
    type Error = <<E as Engine>::Mode as Mode<E>>::Error;
    type Tx<'a>
        = <<E as Engine>::Mode as Mode<E>>::Tx<'a>
    where
        Self: 'a;

    fn run_statement(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        <<E as Engine>::Mode as Mode<E>>::run_statement(self, statement, expect)
    }

    fn run_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        <<E as Engine>::Mode as Mode<E>>::run_bound(self, bound, expect)
    }

    fn complete<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send {
        <<E as Engine>::Mode as Mode<E>>::complete(self, query)
    }

    #[cfg(feature = "sync")]
    fn complete_now<R: QueryResult>(
        &self,
        query: Query<R>,
        now: <<E as Engine>::Mode as Token>::Now,
    ) -> Result<R, Self::Error> {
        <<E as Engine>::Mode as Mode<E>>::complete_now(self, query, now)
    }

    fn begin_tx(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send {
        <<E as Engine>::Mode as Mode<E>>::begin_tx(self, options)
    }

    #[cfg(feature = "sync")]
    fn sync_portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        <<E as Engine>::Mode as Mode<E>>::sync_portal(self)
    }

    #[cfg(feature = "async")]
    fn async_portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        <<E as Engine>::Mode as Mode<E>>::async_portal(self)
    }
}

/// How an open transaction ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxEnd {
    /// Commit the transaction (or release the savepoint).
    Commit,
    /// Roll the transaction (or savepoint) back.
    Rollback,
}

/// An open transaction, in either mode: what [`Connection::begin_tx`] returns.
///
/// Dropping one without ending it rolls it back, as its mode's transaction
/// guard does.
pub trait OpenTransaction: Connection + Sized {
    /// Commits or rolls back the transaction.
    fn end_tx(self, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// How open transactions of one mode end. Implemented by `Immediate` for
/// sync transactions and by `Awaited` for async ones; not public API.
#[doc(hidden)]
pub trait Ends<T>: Mode<T> {
    /// [`OpenTransaction::end_tx`] on `tx`.
    fn end_tx(tx: T, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

#[cfg(feature = "sync")]
impl<T: sync::Transaction + sync::Transactional> Ends<T> for Immediate {
    fn end_tx(tx: T, end: TxEnd) -> impl Future<Output = Result<(), T::Error>> + Send {
        ready(match end {
            TxEnd::Commit => tx.commit(),
            TxEnd::Rollback => tx.rollback(),
        })
    }
}

#[cfg(feature = "async")]
impl<T: asynchronous::Transaction + asynchronous::Transactional> Ends<T> for Awaited {
    async fn end_tx(tx: T, end: TxEnd) -> Result<(), <T as asynchronous::Executor>::Error> {
        match end {
            TxEnd::Commit => tx.commit().await,
            TxEnd::Rollback => tx.rollback().await,
        }
    }
}

impl<T> OpenTransaction for T
where
    T: Engine,
    <T as Engine>::Mode: Ends<T>,
{
    fn end_tx(self, end: TxEnd) -> impl Future<Output = Result<(), Self::Error>> + Send {
        <<T as Engine>::Mode as Ends<T>>::end_tx(self, end)
    }
}

/// Runs `query` on a blocking `connection` and decodes its result, without
/// a future, so the result type needn't be [`Send`]. What the generated sync
/// repository methods call; also `rupa::sync::complete_now`.
///
/// Unlike [`Execute::execute`](crate::exec::Execute::execute) it takes any
/// [`Connection`] of the sync mode, including a repository's, and runs the
/// query as a repository method does, with its `#[loaded]` fields and paging.
///
/// ```
/// # #[cfg(feature = "sync")] {
/// use rupa_core::connection::Connection;
/// use rupa_core::query::{Query, QueryResult};
/// use rupa_core::exec::Immediate;
///
/// fn run<C, R>(conn: &C, query: Query<R>) -> Result<R, C::Error>
/// where
///     C: Connection<Mode = Immediate>,
///     R: QueryResult,
/// {
///     rupa_core::sync::complete_now(conn, query)
/// }
/// # }
/// ```
#[cfg(feature = "sync")]
pub fn complete_now<C, R>(connection: &C, query: Query<R>) -> Result<R, C::Error>
where
    C: Connection<Mode = Immediate> + ?Sized,
    R: QueryResult,
{
    connection.complete_now(query, ())
}

/// Runs the statement built once in `query` with `values` on a sync
/// `connection` and decodes its result: what sync repository methods whose
/// statement doesn't depend on their values do; not public API. `values`
/// is a lookup's key, which may identify no row ([`ResultError::Key`]);
/// other methods' values are always `Ok`. Rows with `#[loaded]` fields run
/// more statements: the call's values are put in place of the slots and the
/// query runs as any query does ([`Connection::complete_now`]).
#[doc(hidden)]
#[cfg(feature = "sync")]
pub fn complete_static_now<C, R>(
    connection: &C,
    query: &StaticQuery<R>,
    values: Result<&[ValueRef<'_>], KeyError>,
) -> Result<R, C::Error>
where
    C: Connection<Mode = Immediate> + ?Sized,
    R: QueryResult,
{
    let built = query.query();

    built.ensure_runnable()?;

    let values = values.map_err(ResultError::Key)?;

    if built.loads().is_some() {
        let owned = built.bind_slots(values).map_err(ResultError::from)?;

        return connection.complete_now(owned, ());
    }

    let outcome = crate::exec::now(connection.run_bound(query.bind(values), built.expect()))?;

    Ok(outcome.decode_for(built)?)
}

/// [`complete_static_now`] on a connection of either mode: what async
/// repository methods whose statement doesn't depend on their values do;
/// not public API.
#[doc(hidden)]
pub fn complete_static<'a, C, R>(
    connection: &'a C,
    query: &'a StaticQuery<R>,
    values: Result<&'a [ValueRef<'a>], KeyError>,
) -> impl Future<Output = Result<R, C::Error>> + Send + 'a
where
    C: Connection + ?Sized,
    R: QueryResult + Send,
{
    let built = query.query();
    let start = built
        .ensure_runnable()
        .and_then(|()| values.map_err(ResultError::Key))
        .and_then(|values| match built.loads() {
            None => Ok(Start::Bound(
                connection.run_bound(query.bind(values), built.expect()),
            )),
            Some(_) => Ok(Start::Owned(connection.complete(built.bind_slots(values)?))),
        });

    async move {
        match start? {
            Start::Bound(run) => Ok(run.await?.decode_for(built)?),
            Start::Owned(complete) => complete.await,
        }
    }
}

/// How [`complete_static`] runs a call: the statement built once with the
/// call's values bound to it, or, for rows with `#[loaded]` fields, a query
/// of its own ([`Query::bind_slots`]). Both futures are made before the
/// returned one, which then holds no `&C` across an await.
enum Start<B, O> {
    Bound(B),
    Owned(O),
}
