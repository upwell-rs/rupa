//! The engines of the `Awaited` mode as connections: what an async
//! executor's transactions give.

use std::convert::Infallible;
use std::future::Future;

use super::{Mode, Token};
use crate::asynchronous;
use crate::connection::{DynPortal, Ends, TxEnd};
#[cfg(feature = "sync")]
use crate::exec::Immediate;
use crate::exec::graph::{self, Script};
use crate::exec::{Awaited, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::tx::TxOptions;

impl Token for Awaited {
    type Now = Infallible;
}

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

impl<T: asynchronous::Transaction + asynchronous::Transactional> Ends<T> for Awaited {
    async fn end_tx(tx: T, end: TxEnd) -> Result<(), <T as asynchronous::Executor>::Error> {
        match end {
            TxEnd::Commit => tx.commit().await,
            TxEnd::Rollback => tx.rollback().await,
        }
    }
}
