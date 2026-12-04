//! Transaction control statements.

/// Transaction isolation level. Dialects without a level reject it when rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IsolationLevel {
    /// `READ UNCOMMITTED`.
    ReadUncommitted,
    /// `READ COMMITTED`.
    ReadCommitted,
    /// `REPEATABLE READ`.
    RepeatableRead,
    /// `SERIALIZABLE`.
    Serializable,
}

/// What a transaction intends to do with the data it touches.
///
/// More intents may be added. A dialect renders the ones it knows and
/// refuses the rest, rather than beginning a plain transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TxAccess {
    /// Reads and writes, taking locks as statements need them.
    #[default]
    ReadWrite,
    /// Only reads. Dialects that cannot enforce it reject it when rendered.
    ReadOnly,
    /// Reads and writes, and declares the write up front: for a transaction
    /// that reads before it writes.
    ///
    /// SQLite begins it with `BEGIN IMMEDIATE`, which takes the write lock at
    /// once, so a concurrent writer waits within its busy timeout. A plain
    /// (deferred) `BEGIN` takes the lock at the first write; if another
    /// connection holds it by then, that write fails with `SQLITE_BUSY`
    /// without waiting. Postgres and MySQL lock rows as statements touch
    /// them, so they begin it like [`TxAccess::ReadWrite`].
    Write,
    /// Only reads, every one of them from the same snapshot of the
    /// database: what a model's query with `#[loaded]` fields runs its
    /// statements in.
    ///
    /// PostgreSQL begins it `ISOLATION LEVEL REPEATABLE READ READ ONLY`,
    /// MySQL with `SET TRANSACTION ISOLATION LEVEL REPEATABLE READ` (for
    /// that transaction only, whatever the session's level) then `START
    /// TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY`; on both, a level
    /// that is given wins. SQLite begins it with a plain (deferred)
    /// `BEGIN`, whose first read takes the snapshot the transaction keeps.
    Snapshot,
}

/// Options for starting a top-level transaction.
///
/// Built from [`TxOptions::default`] with the builder methods; more options
/// may be added, so it cannot be written as a struct literal outside this
/// crate.
///
/// ```
/// use rupa_core::tx::{IsolationLevel, TxAccess, TxOptions};
///
/// let options = TxOptions::default()
///     .isolation(IsolationLevel::Serializable)
///     .write();
///
/// assert_eq!(options.access, TxAccess::Write);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct TxOptions {
    /// The isolation level (`None`: the database's default).
    pub isolation: Option<IsolationLevel>,
    /// What the transaction intends to do.
    pub access: TxAccess,
}

impl TxOptions {
    /// Sets the isolation level.
    pub fn isolation(mut self, level: IsolationLevel) -> Self {
        self.isolation = Some(level);
        self
    }

    /// Makes the transaction read-only ([`TxAccess::ReadOnly`]).
    pub fn read_only(mut self) -> Self {
        self.access = TxAccess::ReadOnly;
        self
    }

    /// Reads every statement from one snapshot ([`TxAccess::Snapshot`]).
    pub fn snapshot(mut self) -> Self {
        self.access = TxAccess::Snapshot;
        self
    }

    /// Declares that the transaction will write ([`TxAccess::Write`]): use it
    /// for a transaction that reads before it writes.
    pub fn write(mut self) -> Self {
        self.access = TxAccess::Write;
        self
    }

    /// Whether these are the default options (which savepoints require).
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Transaction control. Depths start at 1 for the first savepoint inside a
/// transaction; depth 0 is the transaction itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxStatement {
    /// Starts a transaction.
    Begin(TxOptions),
    /// Commits the transaction.
    Commit,
    /// Rolls the transaction back.
    Rollback,
    /// Creates savepoint `n`.
    Savepoint(u32),
    /// Releases (keeps the work of) savepoint `n`.
    ReleaseSavepoint(u32),
    /// Roll back to the savepoint and release it.
    RollbackToSavepoint(u32),
}
