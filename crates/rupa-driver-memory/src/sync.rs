//! The memory backend as a sync executor.

use std::num::NonZeroUsize;

use rupa_core::DynPortal;
use rupa_core::Expect;
use rupa_core::dialect::Memory;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::LockKey;
use rupa_core::query::{Query, QueryResult};
use rupa_core::sync::{Executor, Portal, Transactional, Tx, TxConnection};
use rupa_core::tx::{TxOptions, TxSlot};

use crate::{MemoryDb, MemoryError, SnapshotCursor, Step};

impl Engine for MemoryDb {
    type Mode = Immediate;
}

impl Executor for MemoryDb {
    type Dialect = Memory;
    type Error = MemoryError;

    fn dialect(&self) -> &Memory {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, MemoryError> {
        rupa_core::sync::run_connection(self, query)
    }

    /// A blocking advisory lock blocks the thread while another session
    /// holds the key.
    fn execute(&self, statement: &Statement, _expect: Expect) -> Result<Outcome, MemoryError> {
        let _running = self.gate.statement()?;

        self.locks.usable()?;

        let Statement::Lock(lock) = statement else {
            return self.lock().run_statement(statement);
        };

        let sending = self.locks.before(statement);
        let answer = match Step::of(lock, &self.session) {
            Step::Ready(answer) => answer,
            Step::Wait(None) => {
                self.session.take_blocking(lock.key);

                true
            }
            Step::Wait(Some(timeout)) => self.session.take_within(lock.key, timeout),
        };

        self.finish_lock(sending, answer)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        Some(self)
    }
}

/// A transaction (or, nested, a savepoint) on a [`MemoryDb`]. Rolled back
/// when dropped without `commit`.
pub type MemoryTx<'t> = Tx<&'t MemoryDb>;

impl TxConnection for MemoryDb {
    fn control(&self, statement: TxStatement) -> Result<(), MemoryError> {
        self.run_control(statement)
    }

    /// Nothing can fail in memory: roll back right away.
    fn defer_rollback(&self, depth: u32) {
        self.control_now(rupa_core::tx::rollback_to(depth));
    }

    /// Nothing can fail in memory: release right away.
    fn defer_unlock(&self, key: LockKey) {
        self.session.release(key);
    }

    fn poison(&self) {
        self.locks.poison();
    }

    /// Only a poisoned connection needs cleaning, which fails.
    fn is_dirty(&self) -> bool {
        self.locks.is_poisoned()
    }

    fn clean(&self) -> Result<(), MemoryError> {
        Ok(self.locks.usable()?)
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for MemoryDb {
    type Tx<'t> = MemoryTx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<MemoryTx<'_>, MemoryError> {
        Tx::begin(self, options)
    }
}

/// Streams a snapshot of the result; see [`SnapshotCursor`].
impl Portal for MemoryDb {
    type Cursor<'c> = SnapshotCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<SnapshotCursor<'c>, MemoryError> {
        self.snapshot(&statement)
    }
}
