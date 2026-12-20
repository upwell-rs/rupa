//! Asynchronous executors: the [`Executor`] trait, [`Awaited`], their
//! mode, and how `query.execute` runs a buffered query on one.

use std::future::Future;
use std::pin::Pin;

use super::{Buffered, Engine, ExecError, Execute, Outcome, Step, sealed};
use crate::connection::DynPortal;
use crate::dialect::Dialect;
use crate::error::ResultError;
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::tx::TxOptions;
use crate::tx::asynchronous::{Transaction, Tx, TxConnection};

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

    /// Runs a statement built once ([`StaticQuery`](crate::prepared::StaticQuery))
    /// with the values of one call: what repository methods whose statement
    /// doesn't depend on their values run.
    ///
    /// The default binds the values into a copy of the statement
    /// ([`Bound::to_statement`]) and runs it with
    /// [`execute`](Self::execute). A driver that binds values separately
    /// overrides it: it renders the statement once per dialect
    /// ([`Bound::prepared`]) and binds the call's values borrowed. An
    /// override must make the checks `execute` makes.
    ///
    /// Wrappers and erased handles (`Database`, `BoxExecutor`, `BoxTx`)
    /// forward it to the executor they hold.
    fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        async move {
            let statement = bound.to_statement().map_err(ResultError::from)?;

            self.execute(&statement, expect).await
        }
    }

    /// Runs `query` and decodes its result: the future
    /// `query.execute(&executor)` returns for a buffered query.
    ///
    /// The future is the executor's own, not boxed. The default checks
    /// [`Query::ensure_runnable`], runs the statement with
    /// [`execute`](Self::execute) and decodes the [`Outcome`] with
    /// [`Query::finish`], then runs every statement the result still needs
    /// with `execute` too: a model's `#[loaded]` fields, a
    /// [`Paged`](crate::page::Paged) page past the end's count. A driver's
    /// connection answers it with [`run_connection`], which runs a query
    /// with `#[loaded]` fields in one read-only snapshot when no
    /// transaction is open on it ([`Query::snapshot`]).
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
    /// statement checks out a connection of its own, so the statements of a
    /// query with `#[loaded]` fields run without a snapshot (#242).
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

/// [`Executor::run`] for a driver's connection, `conn`: the default, in
/// one read-only snapshot ([`TxOptions::snapshot`]) committed after the
/// last statement, when `query` runs more statements that want one
/// ([`Query::snapshot`]) and no transaction is open on `conn`. Inside a
/// transaction the statements run in it. A connection that refuses the
/// first statement (a migration session's guard) does so after the
/// snapshot began: the dropped transaction rolls it back, one round trip
/// later.
///
/// ```ignore
/// fn run<R: QueryResult + Send>(
///     &self,
///     query: Query<R>,
/// ) -> impl Future<Output = Result<R, Self::Error>> + Send {
///     rupa_core::asynchronous::run_connection(self, query)
/// }
/// ```
///
/// The snapshot's future is boxed, so every other query's future stays
/// the size of a plain run's and allocates nothing more.
pub async fn run_connection<C: TxConnection, R: QueryResult + Send>(
    conn: &C,
    query: Query<R>,
) -> Result<R, C::Error> {
    if !query.wants_snapshot() || conn.slot().is_open() {
        return run_buffered(conn, query).await;
    }

    Box::pin(run_in_snapshot(conn, query)).await
}

/// Runs `query` on `conn` in one read-only snapshot, committed after its
/// last statement.
async fn run_in_snapshot<C: TxConnection, R: QueryResult + Send>(
    conn: &C,
    query: Query<R>,
) -> Result<R, C::Error> {
    query.ensure_runnable()?;

    let tx = Tx::begin(conn, TxOptions::default().snapshot()).await?;
    let result = run_buffered(&tx, query).await?;

    tx.commit().await?;

    Ok(result)
}

/// [`Executor::run`]'s default: runs the statement, then decodes its
/// buffered [`Outcome`], running whatever statements the result still
/// needs.
async fn run_buffered<E: Executor + ?Sized, R: QueryResult + Send>(
    engine: &E,
    query: Query<R>,
) -> Result<R, E::Error> {
    query.ensure_runnable()?;

    let query = query.in_dialect(engine.dialect().id());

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

impl<E: Executor + ?Sized, R: QueryResult + Send> sealed::Sealed<E, Buffered<Awaited>>
    for Query<R>
{
}

/// A buffered query on an async executor: its [`run`](Executor::run).
impl<E: Executor + ?Sized, R: QueryResult + Send> Execute<E, Buffered<Awaited>> for Query<R> {
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> impl Future<Output = Result<R, E::Error>> + Send {
        engine.run(self)
    }
}
