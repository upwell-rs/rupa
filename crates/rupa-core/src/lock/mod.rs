//! Advisory locks for applications: cross-process mutual exclusion keyed by
//! a typed [`LockKey`], on PostgreSQL, MySQL and the memory backend.
//!
//! ```ignore
//! use rupa::lock::sync::Locking as _;
//! use rupa::lock::{LockKey, LockNamespace};
//!
//! const STACK: LockNamespace = LockNamespace::new("stack");
//!
//! let tx = conn.begin()?;
//! tx.lock(LockKey::new(STACK, stack_id))?;   // held until commit or rollback
//! // .. read and write; another process locking the same key waits
//! tx.commit()?;
//! ```
//!
//! The API comes in two modes with identical names, selected by import:
//! [`sync`] and [`asynchronous`] (feature `async`). Each has
//!
//! - **`Locking`**, on every transaction: `lock` waits for the lock,
//!   `try_lock` returns `None` instead of waiting. The lock is held until
//!   the transaction ends, or until the savepoint it was taken in is rolled
//!   back, and can never outlive the transaction.
//! - **`SessionLocking`**, on every connection: `lock_session` and
//!   `try_lock_session` return a `SessionLock` guard, held across
//!   transactions until it is unlocked or dropped.
//!
//! # Engines
//!
//! | engine | transaction scope | session scope |
//! |---|---|---|
//! | PostgreSQL | `pg_advisory_xact_lock(int4, int4)` | `pg_advisory_lock(int4, int4)` |
//! | MySQL | `GET_LOCK`, released by the driver when the transaction or savepoint ends | `GET_LOCK` / `RELEASE_LOCK` |
//! | memory | the backend's in-process lock table | the same |
//! | SQLite | [`TxError::Unsupported`] | [`TxError::Unsupported`] |
//!
//! SQLite has no named locks; `BEGIN IMMEDIATE` (or any write) already
//! takes the database's single write lock, so writers are serialized
//! without one. Asking for an advisory lock fails with
//! [`TxError::Unsupported`] instead of pretending to lock.
//!
//! Waiting has no limit of its own: PostgreSQL applies the session's
//! `lock_timeout` (reported as the driver's error) and MySQL waits without
//! a timeout. A deadlock between advisory locks is reported by the engine
//! as the driver's error. MySQL's `GET_LOCK` answering `0` while waiting
//! is [`TxError::LockTimeout`], and `NULL` is [`TxError::LockFailed`].
//!
//! # Releasing on drop
//!
//! A sync session guard releases its lock in `Drop`. An async one cannot
//! await there: it calls
//! [`AsyncTxConnection::defer_unlock`](crate::tx::AsyncTxConnection::defer_unlock)
//! instead, and the driver sends the release before the connection's next
//! statement, or when its pool cleans the connection, like the rollback of a
//! dropped async transaction. Until then the lock is still held, so prefer
//! `unlock().await`. A lock whose acquiring future is cancelled may have been
//! taken; it is released the same way.
//!
//! # Keys
//!
//! See [`LockKey`] for the hash, which is stable across versions and
//! languages. RUPA's own locks (the migration runner's) use other key
//! spaces and the reserved namespace prefix [`RESERVED_PREFIX`], so an
//! application key never collides with them.

#[cfg(feature = "async")]
pub mod asynchronous;
mod key;
mod state;
pub mod sync;
#[cfg(test)]
mod tests;

use crate::dialect::{Capability, Dialect};
use crate::error::{ResultError, TxError};
use crate::exec::Outcome;
use crate::ir::{LockScope, LockStatement, LockWait};
use crate::value::{SqlType, Value};

pub use key::{
    KeyHasher, LockKey, LockNamespace, LockValue, MAX_NAMESPACE_LEN, NamespaceError,
    RESERVED_PREFIX, fnv1a64,
};
pub use state::LockState;

/// A transaction-scoped lock that was acquired. It is held until the
/// transaction ends (or the savepoint it was taken in is rolled back),
/// whatever happens to this value: dropping it releases nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locked {
    key: LockKey,
}

impl Locked {
    /// The lock that is held.
    pub fn key(&self) -> LockKey {
        self.key
    }
}

/// `Ok` if `dialect` has advisory locks.
fn check(dialect: &dyn Dialect) -> Result<(), TxError> {
    if dialect.supports(Capability::AdvisoryLocks) {
        Ok(())
    } else {
        Err(TxError::Unsupported {
            dialect: dialect.id(),
            capability: Capability::AdvisoryLocks,
        })
    }
}

/// The statement that takes `key` for `scope`, waiting or not.
fn acquire_statement(key: LockKey, scope: LockScope, wait: LockWait) -> LockStatement {
    LockStatement::acquire(key, scope, wait)
}

/// The boolean a lock statement yields; `None` for `NULL`.
fn answer(outcome: Outcome) -> Result<Option<bool>, ResultError> {
    let Outcome::Rows(mut cursor) = outcome else {
        return Err(ResultError::ShapeMismatch);
    };
    let row = cursor.next_row().ok_or(ResultError::NotFound)??;

    match row.get(0, SqlType::Bool)? {
        Value::Null(_) => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        Value::I16(n) => Ok(Some(n != 0)),
        Value::I32(n) => Ok(Some(n != 0)),
        Value::I64(n) => Ok(Some(n != 0)),
        _ => Err(ResultError::ShapeMismatch),
    }
}

/// What an acquisition's answer means.
fn acquired(key: LockKey, wait: LockWait, answer: Option<bool>) -> Result<bool, TxError> {
    match (answer, wait) {
        (Some(true), _) => Ok(true),
        (Some(false), LockWait::Try) => Ok(false),
        (Some(false), LockWait::Block) => Err(TxError::LockTimeout { key }),
        (None, _) => Err(TxError::LockFailed { key }),
    }
}

/// What a release's answer means.
fn released(key: LockKey, answer: Option<bool>) -> Result<(), TxError> {
    match answer {
        Some(true) => Ok(()),
        _ => Err(TxError::LockNotHeld { key }),
    }
}
