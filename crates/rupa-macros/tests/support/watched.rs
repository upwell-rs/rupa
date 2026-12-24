//! A memory database that hands what runs on it to a [`Watch`] and
//! otherwise behaves as a driver's connection does.

use rupa::core::exec::{Engine, Immediate, Outcome};
use rupa::core::ir::{Statement, TxStatement};
use rupa::core::lock::LockKey;
use rupa::core::prepared::Bound;
use rupa::core::query::{Expect, Query, QueryResult};
use rupa::core::tx::TxSlot;
use rupa::sync::{Executor, Transactional, Tx, TxConnection};
use rupa::{Memory, TxOptions};
use rupa_driver_memory::{MemoryDb, MemoryError};

/// What a [`Watched`] database reports; every hook does nothing by default.
pub trait Watch: Send + Sync + 'static {
    /// A transaction-control statement was sent.
    fn control(&self, _statement: TxStatement) {}

    /// A statement built once is run with `bound`'s values.
    fn bound(&self, _bound: &Bound<'_>) {}
}

/// A memory database reporting to `W`.
pub struct Watched<W> {
    pub db: MemoryDb,
    pub watch: W,
}

impl<W> Engine for Watched<W> {
    type Mode = Immediate;
}

impl<W: Watch> Executor for Watched<W> {
    type Dialect = Memory;
    type Error = MemoryError;

    fn dialect(&self) -> &Memory {
        self.db.dialect()
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MemoryError> {
        self.db.execute(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, MemoryError> {
        self.watch.bound(&bound);

        self.db.execute_bound(bound, expect)
    }

    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, MemoryError> {
        rupa::sync::run_connection(self, query)
    }
}

impl<W: Watch> TxConnection for Watched<W> {
    fn control(&self, statement: TxStatement) -> Result<(), MemoryError> {
        self.watch.control(statement);
        self.db.control(statement)
    }

    fn defer_rollback(&self, depth: u32) {
        self.db.defer_rollback(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.db.defer_unlock(key);
    }

    fn poison(&self) {
        self.db.poison();
    }

    fn is_dirty(&self) -> bool {
        self.db.is_dirty()
    }

    fn clean(&self) -> Result<(), MemoryError> {
        self.db.clean()
    }

    fn slot(&self) -> &TxSlot {
        self.db.slot()
    }
}

impl<W: Watch> Transactional for Watched<W> {
    type Tx<'t>
        = Tx<&'t Watched<W>>
    where
        W: 't;

    fn begin_with(&self, options: TxOptions) -> Result<Tx<&Watched<W>>, MemoryError> {
        Tx::begin(self, options)
    }
}
