//! Asynchronous executors: the [`Executor`] trait, [`Awaited`], their
//! mode, and how `query.execute` runs a buffered query on one.

use std::future::Future;
use std::pin::Pin;

use super::{Buffered, Engine, ExecError, Execute, Outcome, Step};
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
/// transaction, through `&self`. Queries run on it with
/// [`query.execute(&executor)`](Execute::execute), which returns a future
/// of their result.
///
/// `Sync`, because the futures that run on it borrow it across `.await`.
pub trait Executor: Send + Sync + Engine<Mode = Awaited> {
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

    /// Runs `query` and decodes its result: the future
    /// `query.execute(&executor)` returns for a buffered query.
    ///
    /// The future is the executor's own, not boxed. The default checks
    /// [`Query::ensure_runnable`], runs the statement with
    /// [`execute`](Self::execute) and decodes the [`Outcome`] with
    /// [`Query::finish`]; a [`Paged`](crate::page::Paged) page past the end
    /// runs its count with `execute` too.
    ///
    /// A driver may override it to decode its rows where they are, without
    /// buffering them. An override must return what the default returns and
    /// make the same checks: `Query::ensure_runnable`, and whatever its
    /// `execute` refuses (a busy connection, a migration session's guard).
    ///
    /// References, smart pointers, transactions, checked-out connections,
    /// `SecureTx` and `Blocking` forward `run` to the executor they hold, and a pool runs
    /// it on one checked-out connection, so a page's count runs where its
    /// page did. A wrapper or pool of your own should forward it too, or it
    /// runs the default. Erased handles (`Database`, `BoxExecutor`, `BoxTx`
    /// and a repository called through `dyn`) run the default over the
    /// erased `execute`: they reach no override, and over a pool each
    /// statement checks out a connection of its own.
    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send {
        run_buffered(self, query)
    }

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

/// [`Executor::run`]'s default: runs the statement, then decodes its
/// buffered [`Outcome`].
async fn run_buffered<E: Executor + ?Sized, R: QueryResult + Send>(
    engine: &E,
    query: Query<R>,
) -> Result<R, E::Error> {
    query.ensure_runnable()?;

    let outcome = engine.execute(query.statement(), query.expect()).await?;

    let mut step = query.finish(outcome)?;

    loop {
        match step {
            Step::Done(result) => return Ok(result),
            Step::Then(pending) => {
                let outcome = engine
                    .execute(pending.statement(), pending.expect())
                    .await?;

                step = pending.resume(outcome)?;
            }
        }
    }
}

/// The async mode: statements return a future to `.await`. `query.execute`
/// on an async executor returns the executor's [`run`](Executor::run)
/// future, unboxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Awaited {}

/// A buffered query on an async executor: its [`run`](Executor::run).
impl<E: Executor + ?Sized, R: QueryResult + Send> Execute<E, Buffered<Awaited>> for Query<R> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> impl Future<Output = Result<R, E::Error>> + Send {
        engine.run(self)
    }
}
