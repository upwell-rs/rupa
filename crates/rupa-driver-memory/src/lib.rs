//! In-memory RUPA backend. It evaluates the query IR directly and never
//! renders SQL, which keeps the IR honest: anything expressible in it must
//! have a meaning without a database.
//!
//! Semantics follow Postgres where they are observable: three-valued logic,
//! `NULL` ordering (`NULLS LAST` ascending, `NULLS FIRST` descending),
//! `LIKE`, JSON `->`/`->>`, primary-key uniqueness and `NOT NULL` columns.
//!
//! Known differences from Postgres:
//! - Text compares by byte order (Postgres' `C` collation), not by locale.
//! - Type errors surface when a row is evaluated, not when the query is planned.
//! - `->>` on a JSON object or array is unsupported, because jsonb normalizes
//!   their text form.
//! - Raw SQL, and DSL functions without an `eval`, are unsupported.
//!
//! Tables must be registered (the moral equivalent of a migration) before use.
//!
//! Advisory locks (`rupa_core::lock`) live in an in-process [`LockTable`].
//! Each database is one session on it; databases sharing a table contend
//! for its keys as separate connections to one server would. Transaction
//! scope follows PostgreSQL: a lock taken in a transaction is released when
//! it ends, or when the savepoint it was taken in is rolled back.

#![warn(missing_docs)]

#[cfg(feature = "async")]
mod asynchronous;
#[cfg(feature = "dynamic")]
mod driver;
mod error;
mod eval;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod lock_tests;
mod locks;
mod store;
mod table;

use std::convert::Infallible;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rupa_core::column::ColumnMeta;
use rupa_core::dialect::{DialectId, Memory};
use rupa_core::exec::{Engine, Executor, Immediate, Outcome};
use rupa_core::ir::{LockAction, LockStatement, LockWait, Statement, TableRef, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::row::ValueRows;
use rupa_core::tx::{Transactional, Tx, TxConnection, TxOptions, TxSlot};
use rupa_core::{Entity, Expect, Value};

#[cfg(feature = "async")]
pub use asynchronous::{AsyncMemoryDb, AsyncMemoryTx};
#[cfg(feature = "dynamic")]
pub use driver::MemoryDriver;
pub use error::MemoryError;
pub use locks::LockTable;
use locks::Session;
use store::Store;

/// An in-memory database: a synchronous [`Executor`]. With the `async`
/// feature, `db.into_async()` makes it an async executor (`AsyncMemoryDb`).
///
/// Statements run one at a time behind an internal lock, so a database, and
/// a transaction on it, is shared by reference.
#[derive(Debug)]
pub struct MemoryDb {
    store: Mutex<Store>,
    dialect: Memory,
    slot: TxSlot,
    session: Session,
    locks: LockState,
}

impl Default for MemoryDb {
    fn default() -> Self {
        Self::with_store(Store::default(), LockTable::new())
    }
}

impl MemoryDb {
    /// An empty database: register tables before use.
    pub fn new() -> Self {
        Self::default()
    }

    /// A database on `store`, as a new session on `table`.
    fn with_store(store: Store, table: LockTable) -> Self {
        Self {
            store: Mutex::new(store),
            dialect: Memory,
            slot: TxSlot::default(),
            session: Session::new(table),
            locks: LockState::new(DialectId::Memory),
        }
    }

    /// Takes advisory locks on `table`, as a new session, so that they
    /// contend with those of the other databases on it. Locks held on the
    /// previous table are released.
    pub fn with_lock_table(&mut self, table: LockTable) -> &mut Self {
        self.session = Session::new(table);

        self
    }

    /// The advisory-lock table this database's session is on.
    pub fn lock_table(&self) -> &LockTable {
        self.session.table()
    }

    /// Creates (or empties) the table for `E`.
    pub fn register<E: Entity>(&mut self) -> &mut Self {
        self.create_table(E::TABLE, E::COLUMNS.to_vec(), E::ID_COLUMNS)
    }

    /// Creates (or empties) a table from column metadata.
    pub fn create_table(
        &mut self,
        table: TableRef,
        columns: Vec<ColumnMeta>,
        key: &[&'static str],
    ) -> &mut Self {
        self.store_mut().create_table(table, columns, key);

        self
    }

    /// All rows of a table, in insertion order.
    pub fn rows(&self, table: TableRef) -> Option<Vec<Vec<Value>>> {
        self.lock().rows(table).map(<[_]>::to_vec)
    }

    /// The state, exclusively borrowed.
    fn store_mut(&mut self) -> &mut Store {
        self.store.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state, for one statement. A statement that panicked midway may
    /// have changed some rows of a write; the poisoned lock is still usable,
    /// as a database whose write failed is.
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs an advisory-lock statement whose blocking acquisition, if any,
    /// already took the key.
    fn finish_lock(
        &self,
        statement: &Statement,
        lock: &LockStatement,
    ) -> Result<Outcome, MemoryError> {
        let answer = match lock.action {
            LockAction::Acquire {
                wait: LockWait::Block,
                ..
            } => true,
            LockAction::Acquire {
                wait: LockWait::Try,
                ..
            } => self.session.try_take(lock.key),
            LockAction::Release => self.session.release(lock.key),
        };
        let outcome = Outcome::Rows(Box::new(ValueRows::new(vec![vec![Value::Bool(answer)]])));
        let result = self.locks.after(statement, Ok(outcome));

        self.settle();

        result
    }

    /// Releases the locks [`LockState`] says are owed: in memory, at once.
    fn settle(&self) {
        let settled = self.locks.flush(|release| {
            if let Statement::Lock(lock) = release {
                self.session.release(lock.key);
            }

            Ok::<_, Infallible>(())
        });

        match settled {
            Ok(()) => {}
            Err(never) => match never {},
        }
    }

    /// Applies `statement` to the store and releases the locks it ends.
    fn control_now(&self, statement: TxStatement) {
        self.locks.after_control(&statement);
        self.lock().control_now(statement);
        self.settle();
    }
}

/// Whether `lock` waits for its key.
fn blocks(lock: &LockStatement) -> bool {
    matches!(
        lock.action,
        LockAction::Acquire {
            wait: LockWait::Block,
            ..
        }
    )
}

/// A clone is another session on the same lock table, holding nothing.
impl Clone for MemoryDb {
    fn clone(&self) -> Self {
        Self::with_store(self.lock().clone(), self.lock_table().clone())
    }
}

impl Engine for MemoryDb {
    type Completion = Immediate;
}

impl Executor for MemoryDb {
    type Dialect = Memory;
    type Error = MemoryError;

    fn dialect(&self) -> &Memory {
        &self.dialect
    }

    /// A blocking advisory lock blocks the thread while another session
    /// holds the key.
    fn execute(&self, statement: &Statement, _expect: Expect) -> Result<Outcome, MemoryError> {
        let Statement::Lock(lock) = statement else {
            return self.lock().run_statement(statement);
        };

        self.locks.before(statement);

        if blocks(lock) {
            self.session.take_blocking(lock.key);
        }

        self.finish_lock(statement, lock)
    }
}

/// A transaction (or, nested, a savepoint) on a [`MemoryDb`]. Rolled back
/// when dropped without `commit`.
pub type MemoryTx<'t> = Tx<&'t MemoryDb>;

impl TxConnection for MemoryDb {
    fn control(&self, statement: TxStatement) -> Result<(), MemoryError> {
        self.control_now(statement);

        Ok(())
    }

    /// Nothing can fail in memory: roll back right away.
    fn defer_rollback(&self, depth: u32) {
        self.control_now(rupa_core::tx::rollback_to(depth));
    }

    /// Nothing can fail in memory: release right away.
    fn defer_unlock(&self, key: LockKey) {
        self.session.release(key);
    }

    fn is_dirty(&self) -> bool {
        false
    }

    fn clean(&self) -> Result<(), MemoryError> {
        Ok(())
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
