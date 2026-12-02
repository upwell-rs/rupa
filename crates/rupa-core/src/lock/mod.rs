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
//!   `try_lock` returns `None` instead of waiting, and `lock_with_timeout`
//!   waits at most a given time. The lock is held until the transaction
//!   ends, or until the savepoint it was taken in is rolled back, and can
//!   never outlive the transaction. A lock taken in a savepoint that is
//!   released (committed) belongs to the enclosing transaction from then on,
//!   as on PostgreSQL.
//! - **`SessionLocking`**, on every connection: `lock_session`,
//!   `try_lock_session` and `lock_session_with_timeout` return a
//!   `SessionLock` guard, held across transactions until it is unlocked or
//!   dropped.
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
//! # Waiting and timeouts
//!
//! `lock` and `lock_session` wait without a limit of their own: PostgreSQL
//! applies the session's `lock_timeout`, MySQL waits forever. A deadlock
//! between advisory locks, or that `lock_timeout`, is reported as the
//! driver's error (SQLSTATE `40P01` / `55P03`; typed error kinds for them are
//! #31's).
//!
//! The `*_with_timeout` variants give up with [`TxError::LockTimeout`]:
//!
//! - **MySQL**: `GET_LOCK(name, seconds)`, the timeout rounded up to whole
//!   seconds.
//! - **PostgreSQL**: one statement sets `lock_timeout` with
//!   `set_config(.., is_local => true)`, takes the lock, and restores the
//!   previous value, so the timeout never applies to anything else. A
//!   transaction-scoped wait runs in a savepoint, rolled back on timeout, so
//!   the transaction stays usable as on MySQL. Outside a transaction the
//!   setting lasts only for the statement's own implicit transaction. A
//!   session wait *inside* an open transaction that times out aborts that
//!   transaction, as any PostgreSQL error does; take session locks outside
//!   transactions.
//! - **memory**: a timed wait on the lock table.
//!
//! MySQL's `GET_LOCK` answering `NULL` is [`TxError::LockFailed`].
//!
//! # Releasing on drop, and poisoning
//!
//! A sync session guard releases its lock in `Drop`. An async one cannot
//! await there: it calls
//! [`asynchronous::TxConnection::defer_unlock`](crate::asynchronous::TxConnection::defer_unlock)
//! instead, and the driver sends the release before the connection's next
//! statement, or when its pool cleans the connection, like the rollback of a
//! dropped async transaction. Until then the lock is still held, so prefer
//! `unlock().await`.
//!
//! Session locks are counted: a session that takes a key twice must release
//! it twice. An operation whose outcome is unknown therefore cannot be
//! repaired: releasing "just in case" could drop an earlier hold and break
//! exclusion silently, and not releasing could leak one. So an async session
//! acquisition or `unlock` cancelled in flight, a deferred release that is
//! cancelled or fails, and a sync release that fails all
//! [`poison`](crate::sync::TxConnection::poison) the connection: every later
//! statement fails with [`TxError::Poisoned`], and pools discard it, which
//! closes the session and so releases its locks.
//!
//! The same holds for a transaction `lock` (timed or not) cancelled in
//! flight where transaction scope is emulated with session locks (MySQL,
//! memory): the enclosing transaction then fails with
//! [`TxError::Poisoned`]. On PostgreSQL the server owns transaction scope,
//! so the transaction's end settles a cancelled acquisition and nothing is
//! poisoned.
//!
//! # Keys
//!
//! See [`LockKey`] for the hash, which is stable across versions and
//! languages. RUPA's own locks (the migration runner's) use other key
//! spaces and the reserved namespace prefix [`RESERVED_PREFIX`], so an
//! application key never collides with them.

#[cfg(feature = "async")]
pub mod asynchronous;
#[cfg(all(test, feature = "sync"))]
mod guard_tests;
mod key;
mod state;
#[cfg(feature = "sync")]
pub mod sync;
#[cfg(test)]
mod tests;

use std::time::Duration;

#[cfg(any(feature = "sync", feature = "async"))]
use crate::dialect::{Capability, Dialect};
use crate::error::ResultError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::TxError;
use crate::exec::Outcome;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::ir::{LockScope, LockStatement, LockWait};
use crate::value::{SqlType, Value};

pub use key::{
    KeyHasher, LockKey, LockNamespace, LockValue, MAX_NAMESPACE_LEN, NamespaceError,
    RESERVED_PREFIX, fnv1a64,
};
pub use state::{LockState, OwedRelease, Sending};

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
#[cfg(any(feature = "sync", feature = "async"))]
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

/// The longest timeout a `*_with_timeout` wait accepts on every engine:
/// PostgreSQL's `lock_timeout` takes at most `i32::MAX` milliseconds. A
/// longer one fails with [`TxError::LockTimeoutTooLong`].
pub const MAX_LOCK_TIMEOUT: Duration = Duration::from_millis(i32::MAX as u64);

/// Refuses a `timeout` longer than [`MAX_LOCK_TIMEOUT`]. Millisecond engines
/// round up, so a timeout with a sub-millisecond rest past the limit fails
/// too.
#[cfg(any(feature = "sync", feature = "async"))]
fn timeout_fits(key: LockKey, timeout: Duration) -> Result<(), TxError> {
    if timeout > MAX_LOCK_TIMEOUT {
        return Err(TxError::LockTimeoutTooLong { key, timeout });
    }

    Ok(())
}

/// The statement that takes `key` for `scope`, waiting or not. Fails if a
/// timed wait exceeds [`MAX_LOCK_TIMEOUT`].
#[cfg(any(feature = "sync", feature = "async"))]
fn acquire_statement(
    key: LockKey,
    scope: LockScope,
    wait: LockWait,
) -> Result<LockStatement, TxError> {
    if let LockWait::Timeout(timeout) = wait {
        timeout_fits(key, timeout)?;
    }

    Ok(LockStatement::acquire(key, scope, wait))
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
#[cfg(any(feature = "sync", feature = "async"))]
fn acquired(key: LockKey, wait: LockWait, answer: Option<bool>) -> Result<bool, TxError> {
    match (answer, wait) {
        (Some(true), _) => Ok(true),
        (Some(false), LockWait::Try) => Ok(false),
        (Some(false), LockWait::Block | LockWait::Timeout(_)) => Err(TxError::LockTimeout { key }),
        (None, _) => Err(TxError::LockFailed { key }),
    }
}

/// What a release's answer means.
#[cfg(any(feature = "sync", feature = "async"))]
fn released(key: LockKey, answer: Option<bool>) -> Result<(), TxError> {
    match answer {
        Some(true) => Ok(()),
        _ => Err(TxError::LockNotHeld { key }),
    }
}
