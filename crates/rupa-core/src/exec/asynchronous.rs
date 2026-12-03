//! Asynchronous executors: the [`Executor`] trait, and [`Awaited`], how
//! queries complete on one.

use std::future::Future;
use std::pin::Pin;

use super::{Completion, Engine, ExecError, Outcome, Step};
use crate::connection::DynPortal;
use crate::dialect::Dialect;
use crate::ir::Statement;
use crate::query::{Expect, Query, QueryResult};

/// A boxed, `Send` future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an async executor",
    note = "synchronous executors implement `sync::Executor`"
)]
/// An asynchronous executor: runs statements on a pool, a connection or a
/// transaction, through `&self`. Queries run on it with [`Query::execute`],
/// which returns a future of their result.
///
/// `Sync`, because the futures that run on it borrow it across `.await`.
pub trait Executor: Send + Sync + Engine<Completion = Awaited> {
    /// The SQL dialect statements are rendered in.
    type Dialect: Dialect;
    /// The driver's error type.
    type Error: ExecError;

    /// This executor's dialect.
    fn dialect(&self) -> &Self::Dialect;

    /// Runs one statement. `expect` says what result shape the caller
    /// wants, so drivers can stop fetching early.
    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send;

    /// This executor as a [`DynPortal`], when it streams: what a repository
    /// trait's streamed methods, an erased transaction (`BoxTx`) and
    /// `Connection::async_portal` stream through.
    ///
    /// Defaults to `None`, for an executor that doesn't stream: `Blocking`.
    /// A driver's connection and a pool, which are `Portal`s, answer
    /// `Some(self)`; a `SingleConnection` lends one that waits for its
    /// connection, when the connection lends one; transactions,
    /// checked-out connections, `SecureTx`, `Database`, `BoxExecutor` and
    /// references and smart pointers forward the answer of what they hold.
    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        None
    }
}

/// Runs `query` on `engine` without boxing: the future [`Awaited`] boxes.
/// Not public API: use [`Query::execute`].
#[doc(hidden)]
pub async fn complete_unboxed<E: Executor + ?Sized, R: QueryResult>(
    engine: &E,
    query: Query<R>,
) -> Result<R, E::Error> {
    query.ensure_runnable()?;

    let outcome = engine.execute(query.statement(), query.expect()).await?;

    match query.finish(outcome)? {
        Step::Done(result) => Ok(result),
        Step::Then(pending) => {
            let count = pending.query();
            let outcome = engine.execute(count.statement(), count.expect()).await?;

            Ok(pending.resume(outcome)?)
        }
    }
}

/// Completes queries through a future: `execute` returns a boxed future of
/// `Result<R, E::Error>`, to `.await`.
///
/// [`Query::execute`] on an async engine therefore allocates one boxed
/// future per call: [`Completion::Output`](super::Completion::Output) has
/// to name the executor's `async` future, which needs `impl Trait` in
/// associated types, still unstable. Generated repository methods do not
/// pay it: they run through the hidden `rupa_core::connection::complete`,
/// whose future stays unboxed (a call through the repository trait then
/// boxes only its own method's future, in a `RepoFuture`). The box goes away once `impl Trait` in
/// associated types is stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Awaited {}

impl<E: Executor + ?Sized, R: QueryResult + Send> Completion<E, R> for Awaited {
    type Output<'e>
        = BoxFuture<'e, Result<R, E::Error>>
    where
        E: 'e,
        R: 'e;

    fn complete<'e>(engine: &'e E, query: Query<R>) -> Self::Output<'e>
    where
        R: 'e,
    {
        Box::pin(complete_unboxed(engine, query))
    }
}
