//! Synchronous executors: the [`Executor`] trait, and [`Immediate`], how
//! queries complete on one.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use super::{Completion, Engine, ExecError, Outcome, Step};
use crate::connection::DynPortal;
use crate::dialect::Dialect;
use crate::ir::Statement;
use crate::query::{Expect, Query, QueryResult};

#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a synchronous executor",
    note = "async executors implement `asynchronous::Executor`; `query.execute(&engine).await` runs on those"
)]
/// A synchronous executor: runs statements on a pool, a connection or a
/// transaction, through `&self`. Queries run on it with [`Query::execute`],
/// which returns their result.
///
/// [`Query::execute`]: crate::query::Query::execute
pub trait Executor: Engine<Completion = Immediate> {
    /// The SQL dialect statements are rendered in.
    type Dialect: Dialect;
    /// The driver's error type.
    type Error: ExecError;

    /// This executor's dialect.
    fn dialect(&self) -> &Self::Dialect;

    /// Runs one statement. `expect` says what result shape the caller
    /// wants, so drivers can stop fetching early.
    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Self::Error>;

    /// This executor as a [`DynPortal`], when it streams: what a repository
    /// trait's streamed methods, an erased transaction (`BoxTx`) and
    /// `Connection::sync_portal` stream through.
    ///
    /// Defaults to `None`, for an executor that doesn't stream. A driver's
    /// connection and a pool, which are `Portal`s, answer `Some(self)`;
    /// transactions, checked-out connections, `SecureTx`, `BoxExecutor` and
    /// references and smart pointers forward the answer of what they hold.
    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        None
    }
}

/// Completes queries synchronously: `execute` returns `Result<R, E::Error>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Immediate {}

impl<E: Executor + ?Sized, R: QueryResult> Completion<E, R> for Immediate {
    type Output<'e>
        = Result<R, E::Error>
    where
        E: 'e,
        R: 'e;

    fn complete<'e>(engine: &'e E, query: Query<R>) -> Self::Output<'e>
    where
        R: 'e,
    {
        query.ensure_runnable()?;

        let outcome = engine.execute(query.statement(), query.expect())?;

        match query.finish(outcome)? {
            Step::Done(result) => Ok(result),
            Step::Then(pending) => {
                let count = pending.query();
                let outcome = engine.execute(count.statement(), count.expect())?;

                Ok(pending.resume(outcome)?)
            }
        }
    }
}

/// The value of a future that is already complete, as every future of an
/// [`Immediate`] connection is: it is polled once, without a runtime.
///
/// # Panics
///
/// If `future` is still pending, which only a future that actually waits can
/// be. [`Connection`](crate::connection::Connection)s whose `Mode` is
/// `Immediate` never return one.
pub fn now<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("an immediate connection returned a pending future"),
    }
}
