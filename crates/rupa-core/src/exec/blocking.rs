//! [`Blocking`]: a sync executor, transaction or pool driven from async code.

use std::future::Future;

use super::{Awaited, Engine, ExecError, Outcome};
use crate::asynchronous::{Executor, Transaction, Transactional, TxConnection};
use crate::ir::{Statement, TxStatement};
use crate::lock::{LockKey, LockState};
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};
use crate::sync::{
    Executor as SyncExecutor, Transaction as SyncTransaction, Transactional as SyncTransactional,
    TxConnection as SyncTxConnection,
};
use crate::tx::{TxOptions, TxSlot, rollback_to};

/// A sync executor used as an async [`Executor`]: each call runs the
/// statement synchronously and returns a future with no await point.
/// `query.execute` (its `run`) runs when that future is first polled;
/// `execute` runs before it returns.
///
/// For code written against the async traits, such as an async migration
/// runner, over a sync driver. Repositories need no adapter: every
/// [`Connection`](crate::connection::Connection), sync or async, runs their
/// async methods. It blocks the calling thread for the duration of the
/// statement, so inside an async runtime prefer an async driver.
#[derive(Debug)]
pub struct Blocking<E>(pub E);

impl<E: SyncExecutor + Send + Sync> Executor for Blocking<E> {
    type Dialect = E::Dialect;
    type Error = E::Error;

    fn dialect(&self) -> &E::Dialect {
        self.0.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
        std::future::ready(self.0.execute(statement, expect))
    }

    fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
        std::future::ready(self.0.execute_bound(bound, expect))
    }

    async fn run<R: QueryResult + Send>(&self, query: Query<R>) -> Result<R, E::Error> {
        self.0.run(query)
    }
}

impl<E: SyncExecutor + Send + Sync> Engine for Blocking<E> {
    type Mode = Awaited;
}

/// A sync connection's transactions, driven from async code. Dropping an open
/// [`Tx`](crate::asynchronous::Tx) on it rolls back immediately, as a sync
/// transaction would.
impl<E: SyncTxConnection + Sync> TxConnection for Blocking<E> {
    fn control(&self, statement: TxStatement) -> impl Future<Output = Result<(), E::Error>> + Send {
        std::future::ready(self.0.control(statement))
    }

    fn defer_rollback(&self, depth: u32) {
        if self.0.control(rollback_to(depth)).is_err() {
            self.0.defer_rollback(depth);
        }
    }

    /// Releases at once: a sync connection can. A release the database
    /// refused is deferred to the sync connection; one whose answer was
    /// lost poisons it.
    fn defer_unlock(&self, key: LockKey) {
        let release = LockState::release(key);

        match self.0.execute(&release, Expect::Exists) {
            Ok(_) => {}
            Err(e) if e.outcome_unknown() => self.0.poison(),
            Err(_) => self.0.defer_unlock(key),
        }
    }

    fn poison(&self) {
        self.0.poison();
    }

    fn is_dirty(&self) -> bool {
        self.0.is_dirty()
    }

    fn clean(&self) -> impl Future<Output = Result<(), E::Error>> + Send {
        std::future::ready(self.0.clean())
    }

    fn slot(&self) -> &TxSlot {
        self.0.slot()
    }
}

/// A sync executor's transactions, driven from async code: each is the sync
/// transaction, so dropping one open rolls it back immediately.
impl<E: SyncTransactional + Send + Sync> Transactional for Blocking<E> {
    type Tx<'t>
        = Blocking<E::Tx<'t>>
    where
        Self: 't;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Blocking<E::Tx<'_>>, E::Error>> + Send {
        std::future::ready(self.0.begin_with(options).map(Blocking))
    }
}

impl<T: SyncTransaction + SyncTransactional + Send + Sync> Transaction for Blocking<T> {
    fn commit(self) -> impl Future<Output = Result<(), T::Error>> + Send {
        std::future::ready(self.0.commit())
    }

    fn rollback(self) -> impl Future<Output = Result<(), T::Error>> + Send {
        std::future::ready(self.0.rollback())
    }
}
