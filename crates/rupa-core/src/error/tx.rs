//! [`TxError`]: misuse of the transaction API.

use crate::dialect::{Capability, DialectId};
use crate::lock::LockKey;

use super::{ErrorKind, TimeoutKind};

/// Misuse of the transaction API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum TxError {
    /// A repository tried to use a transaction after commit or rollback.
    #[error("transaction context is closed")]
    Closed,
    /// Isolation level and read-only can only be set on a top-level
    /// transaction; nested transactions are savepoints.
    #[error("transaction options (isolation, read-only) cannot be set on a nested transaction")]
    OptionsOnNested,
    /// A streamed result (`query.execute(&tx)` on a `Portal`) is still open on the connection,
    /// and the driver can't run this statement beside it until that result
    /// is dropped or read to the end. Today every driver refuses every
    /// statement there; one whose backend can interleave them may allow
    /// some later. Not retryable as such: drop the result first, or stream on
    /// a connection of its own.
    #[error("the connection is reading a streamed result")]
    Busy,
    /// A streamed result was asked, at run time, of a connection that
    /// doesn't stream: `Blocking` (or a `SingleConnection` over it) behind
    /// an erased handle (`Database`, `BoxExecutor`, `BoxTx`) or a
    /// repository trait (`Arc<dyn Trait>`, generic code), or a sync
    /// connection under an async repository's trait, whose cursor isn't
    /// `Send`. Stream on a pool, connection or transaction of the
    /// repository's mode.
    #[error(
        "this connection can't stream rows: pools, connections and transactions stream, \
         in their own mode (`Blocking` doesn't)"
    )]
    CannotStream,
    /// A transaction or savepoint is already open at this depth on the
    /// connection; open a nested one on the innermost transaction instead.
    #[error("a transaction is already open at this depth; nest inside the innermost one")]
    AlreadyOpen,
    /// The dialect lacks a capability the transaction needs, e.g.
    /// `NativeRls` for `try_begin_with_security`.
    #[error("dialect {dialect:?} does not support {capability:?}")]
    Unsupported {
        /// The executor's dialect.
        dialect: DialectId,
        /// The missing capability.
        capability: Capability,
    },
    /// Waiting for an advisory lock timed out: a `*_with_timeout` wait ran
    /// out, or MySQL's `GET_LOCK` gave up. A wait without a timeout that
    /// PostgreSQL's session `lock_timeout` ends is a driver error instead
    /// (SQLSTATE `55P03`, of [`TimeoutKind::Lock`]).
    #[error("timed out waiting for advisory lock {key}")]
    LockTimeout {
        /// The lock waited for.
        key: LockKey,
    },
    /// A `*_with_timeout` wait was longer than every engine can wait:
    /// [`MAX_LOCK_TIMEOUT`](crate::lock::MAX_LOCK_TIMEOUT), PostgreSQL's
    /// `lock_timeout` limit of `i32::MAX` milliseconds (about 24.8 days).
    /// Refused before anything is sent.
    #[error("advisory lock {key}: a timeout of {timeout:?} exceeds the longest wait, {max:?}", max = crate::lock::MAX_LOCK_TIMEOUT)]
    LockTimeoutTooLong {
        /// The lock to wait for.
        key: LockKey,
        /// The timeout asked for.
        timeout: std::time::Duration,
    },
    /// The engine could not take an advisory lock and said so only by
    /// returning `NULL` (MySQL's `GET_LOCK`, e.g. when the thread is killed).
    #[error("advisory lock {key} could not be acquired")]
    LockFailed {
        /// The lock asked for.
        key: LockKey,
    },
    /// A session lock was released that this session did not hold.
    #[error("advisory lock {key} is not held by this session")]
    LockNotHeld {
        /// The lock released.
        key: LockKey,
    },
    /// An operation on this connection was cancelled (or failed) midway, so
    /// its session state is unknown: an advisory-lock operation (which locks
    /// the session holds), or an async transaction-control statement
    /// (whether a transaction or savepoint is open, or a `COMMIT` took
    /// effect). The connection must be discarded; pools do so when they
    /// recycle it.
    #[error(
        "the connection's session state (advisory locks or open transaction) is unknown after an interrupted operation; discard it"
    )]
    Poisoned,
}

impl TxError {
    /// [`TimeoutKind::Lock`] for an advisory-lock wait that ran out
    /// ([`TxError::LockTimeout`]), [`ErrorKind::Other`] for the rest.
    pub fn kind(&self) -> ErrorKind {
        match self {
            TxError::LockTimeout { .. } => ErrorKind::Timeout(TimeoutKind::Lock),
            _ => ErrorKind::Other,
        }
    }
}
