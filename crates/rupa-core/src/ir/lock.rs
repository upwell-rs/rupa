//! Advisory-lock statements.

use std::time::Duration;

use crate::lock::LockKey;

/// How long a lock is held once acquired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LockScope {
    /// Until the transaction (or the savepoint it was taken in) ends.
    Transaction,
    /// Until it is released, or the connection closes.
    Session,
}

/// Whether acquiring waits for another holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LockWait {
    /// Wait until the lock is free.
    Block,
    /// Give up at once if another session holds it.
    Try,
    /// Wait at most this long. MySQL rounds it up to whole seconds;
    /// PostgreSQL to whole milliseconds, at least one.
    Timeout(Duration),
}

/// What a [`LockStatement`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LockAction {
    /// Takes the lock.
    Acquire {
        /// How long it is held.
        scope: LockScope,
        /// Whether to wait for it.
        wait: LockWait,
    },
    /// Releases one hold of a session lock.
    Release,
}

/// Takes or releases an advisory lock. Yields one row with one nullable
/// boolean: `true` when acquired (or released), `false` when another session
/// holds it (or this one did not), `NULL` when the engine reports an error
/// as a value (MySQL's `GET_LOCK`).
///
/// The key's hash is rendered as bound parameters, never as SQL text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LockStatement {
    /// The lock.
    pub key: LockKey,
    /// What to do with it.
    pub action: LockAction,
}

impl LockStatement {
    /// Acquires `key` for `scope`, waiting or not.
    pub const fn acquire(key: LockKey, scope: LockScope, wait: LockWait) -> Self {
        Self {
            key,
            action: LockAction::Acquire { scope, wait },
        }
    }

    /// Releases one session hold of `key`.
    pub const fn release(key: LockKey) -> Self {
        Self {
            key,
            action: LockAction::Release,
        }
    }
}
