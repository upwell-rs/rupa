//! In-memory RUPA backend. It evaluates the query IR directly and never
//! renders SQL, which keeps the IR honest: anything expressible in it must
//! have a meaning without a database.
//!
//! <div class="warning">
//!
//! **A test double, not a database.** This backend exists for small, quick
//! tests of rupa itself and of code built on it. It imitates PostgreSQL only
//! partly (see the differences below) and is not meant for real use: not
//! for applications, not for prototypes that may grow into one. Anything
//! beyond a quick test should run on SQLite, which has a real in-memory
//! mode (`rupa-driver-rusqlite`, or `rupa-driver-sqlx` with SQLite, and a
//! `:memory:` database).
//!
//! </div>
//!
//! Semantics follow Postgres where they are observable: three-valued logic,
//! `NULL` ordering (`NULLS LAST` ascending, `NULLS FIRST` descending),
//! `LIKE`, JSON `->`/`->>`, primary-key and declared unique-key uniqueness,
//! foreign keys (once enabled with [`MemoryDb::foreign_keys`]), upserts
//! (`ON CONFLICT`) and `NOT NULL` columns.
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
mod insert;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod lock_tests;
mod locks;
mod store;
mod table;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rupa_core::column::ColumnMeta;
use rupa_core::dialect::{DialectId, Memory};
use rupa_core::exec::{Engine, Executor, Immediate, Outcome};
use rupa_core::ir::{LockAction, LockStatement, LockWait, Statement, TableRef, TxStatement};
use rupa_core::lock::{LockKey, LockState, Sending};
use rupa_core::row::ValueRows;
use rupa_core::tx::{Transactional, Tx, TxConnection, TxOptions, TxSlot};
use rupa_core::{Entity, Expect, UniqueKey, Value};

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
    /// previous table are released, and so is what the session owed or
    /// recorded about them (a poison included).
    pub fn with_lock_table(&mut self, table: LockTable) -> &mut Self {
        self.session = Session::new(table);
        self.locks = LockState::new(DialectId::Memory);

        self
    }

    /// The advisory-lock table this database's session is on.
    pub fn lock_table(&self) -> &LockTable {
        self.session.table()
    }

    /// Creates (or empties) the table for `E`, with the unique keys `E`
    /// declares ([`Relation::UNIQUE_KEYS`](rupa_core::Relation::UNIQUE_KEYS)).
    pub fn register<E: Entity>(&mut self) -> &mut Self {
        self.create_table(E::TABLE, E::COLUMNS.to_vec(), E::ID_COLUMNS);

        for key in E::UNIQUE_KEYS.unwrap_or_default() {
            self.unique_key(E::TABLE, *key);
        }

        self
    }

    /// Enforces the foreign keys `E` declares (`#[column(references = ..)]`,
    /// `#[entity(foreign_key(..))]`), as a schema that declares them does:
    /// a statement that leaves a row of `E` without the row it references,
    /// or deletes or changes the key of a referenced row, fails with
    /// [`MemoryError::ForeignKeyViolation`] and changes nothing. A key with
    /// a `NULL` in it references nothing.
    ///
    /// Not enabled by [`register`](Self::register), since a SQL schema need
    /// not declare the references an entity does. Registering `E` again
    /// drops them.
    ///
    /// This exists so tests and the conformance suite can exercise
    /// foreign-key behaviour without a database. It is not a reason to run
    /// on this backend: like the rest of `rupa-driver-memory`, it is a test
    /// double. Use in-memory SQLite for anything beyond a quick test.
    ///
    /// # Panics
    ///
    /// When `E`'s table or a table it references is not registered.
    pub fn foreign_keys<E: Entity>(&mut self) -> &mut Self {
        let store = self.store_mut();
        for column in E::COLUMNS {
            if let Some(reference) = column.references {
                store.add_foreign_key(E::TABLE, std::slice::from_ref(&column.name), reference);
            }
        }

        for key in E::KEY_REFERENCES {
            store.add_foreign_key(E::TABLE, key.columns, key.references);
        }

        self
    }

    /// Adds a unique key to a table created with
    /// [`create_table`](Self::create_table): inserts and updates that would
    /// duplicate it fail, and upserts can target it.
    ///
    /// # Panics
    ///
    /// When the table is not registered or lacks one of the key's columns.
    pub fn unique_key(&mut self, table: TableRef, key: UniqueKey) -> &mut Self {
        self.store_mut().add_unique(table, key);

        self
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

    /// Finishes an advisory-lock statement whose key was taken or released
    /// (`answer`), or not.
    fn finish_lock(&self, sending: Sending<'_>, answer: bool) -> Result<Outcome, MemoryError> {
        let outcome = Outcome::Rows(Box::new(ValueRows::new(vec![vec![Value::Bool(answer)]])));
        let result = sending.after(Ok(outcome));

        self.settle();

        result
    }

    /// Releases the locks [`LockState`] says are owed: in memory, at once.
    /// Nothing is owed on a poisoned connection, which only fails.
    fn settle(&self) {
        let _poisoned = self.locks.flush(|release| {
            if let Statement::Lock(lock) = release {
                self.session.release(lock.key);
            }

            Ok::<_, MemoryError>(())
        });
    }

    /// Applies `statement` to the store and releases the locks it ends.
    fn control_now(&self, statement: TxStatement) {
        self.locks.after_control(&statement);
        self.lock().control_now(statement);
        self.settle();
    }
}

/// How a lock statement is answered without waiting: `Ready` with the
/// answer, or `Wait` for the key, at most so long (`None`: forever).
pub(crate) enum Step {
    /// Answered at once.
    Ready(bool),
    /// Wait for the key, at most so long (`None`: forever).
    Wait(Option<Duration>),
}

impl Step {
    /// The first step of `lock` on `session`.
    pub(crate) fn of(lock: &LockStatement, session: &Session) -> Self {
        match lock.action {
            LockAction::Release => Self::Ready(session.release(lock.key)),
            LockAction::Acquire {
                wait: LockWait::Try | LockWait::Timeout(Duration::ZERO),
                ..
            } => Self::Ready(session.try_take(lock.key)),
            LockAction::Acquire {
                wait: LockWait::Block,
                ..
            } => Self::Wait(None),
            LockAction::Acquire {
                wait: LockWait::Timeout(timeout),
                ..
            } => Self::Wait(Some(timeout)),
        }
    }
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
}

/// A transaction (or, nested, a savepoint) on a [`MemoryDb`]. Rolled back
/// when dropped without `commit`.
pub type MemoryTx<'t> = Tx<&'t MemoryDb>;

impl TxConnection for MemoryDb {
    fn control(&self, statement: TxStatement) -> Result<(), MemoryError> {
        self.locks.usable()?;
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
