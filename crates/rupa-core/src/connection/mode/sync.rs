//! The engines of the `Immediate` mode as connections: what a sync
//! executor's transactions give.

use std::future::{Future, ready};

use super::{Mode, Token};
use crate::connection::{DynPortal, Ends, TxEnd};
#[cfg(feature = "async")]
use crate::exec::Awaited;
use crate::exec::graph::{self, Script};
use crate::exec::{Immediate, Outcome};
use crate::ir::Statement;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::sync;
use crate::tx::TxOptions;

impl Token for Immediate {
    type Now = ();
}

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

impl<T: sync::Transaction + sync::Transactional> Ends<T> for Immediate {
    fn end_tx(tx: T, end: TxEnd) -> impl Future<Output = Result<(), T::Error>> + Send {
        ready(match end {
            TxEnd::Commit => tx.commit(),
            TxEnd::Rollback => tx.rollback(),
        })
    }
}
