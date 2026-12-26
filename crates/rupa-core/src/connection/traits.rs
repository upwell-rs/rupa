//! The [`Connection`] trait, and its implementation for every engine
//! through the [`Mode`] of the engine.

use std::future::Future;

use crate::dialect::Dialect;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::graph::Script;
use crate::exec::{Engine, ExecError, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::tx::TxOptions;

#[cfg(any(feature = "sync", feature = "async"))]
use super::DynPortal;
#[cfg(feature = "sync")]
use super::Token;
use super::{Mode, OpenTransaction};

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

    /// Runs `script`: in one transaction, a savepoint on a transaction,
    /// unless it is a single statement. What repository methods do with a
    /// `Write`; not public API.
    #[doc(hidden)]
    #[cfg(any(feature = "sync", feature = "async"))]
    fn run_script(
        &self,
        script: &mut (dyn Script + Send),
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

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

    #[cfg(any(feature = "sync", feature = "async"))]
    fn run_script(
        &self,
        script: &mut (dyn Script + Send),
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        <<E as Engine>::Mode as Mode<E>>::run_script(self, script)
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
