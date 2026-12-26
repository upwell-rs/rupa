//! Transactions.
//!
//! Two APIs over the same machinery:
//!
//! - **Guard:** `begin()` returns a transaction that is itself an executor,
//!   so code generic over its mode's `Executor` runs unchanged
//!   inside or outside a transaction. Calling `begin()` on a transaction opens
//!   a nested one (a savepoint).
//! - **Closure:** `transaction(|tx| ..)` commits on `Ok` and rolls back on `Err`.
//!
//! Every method takes `&self`: two repositories share one transaction by
//! borrowing it, and `commit(self)` cannot run while either still does.
//! Statements sent to a transaction while one of its savepoints is open run
//! inside that savepoint.
//!
//! # Who implements what
//!
//! Drivers implement their mode's `TxConnection` (`sync::TxConnection` or
//! `asynchronous::TxConnection`): "run this transaction-control statement"
//! plus the dirty-connection bookkeeping below. Everything else lives here,
//! once, in each mode:
//!
//! - `Tx`, the transaction guard, generic over how it holds the
//!   connection: borrowed (`Tx<&Conn>`, what `begin()` returns) or
//!   owned (`Tx<Box<Conn>>`, what a pool's `begin()` returns, so a
//!   transaction can outlive the borrow of its pool, e.g. in a request scope).
//! - `Transactional` for the guards themselves;
//!   a driver implements them for its connection in four lines, returning
//!   `Tx::begin(self, options)`.
//!
//! # Dropping an open transaction
//!
//! A transaction dropped without `commit` or `rollback` is rolled back:
//!
//! - **Sync:** immediately, in `Drop`. If that fails (the connection broke),
//!   the rollback is deferred like an async one.
//! - **Async:** `Drop` cannot await. The connection is marked dirty instead
//!   (`asynchronous::TxConnection::defer_rollback`), and the driver sends the
//!   rollback before the connection's next statement. Pools check `is_dirty`
//!   and `clean` connections when they are returned.
//!
//! # Cancelling a transaction-control statement
//!
//! An async `begin`, `commit` or `rollback` (on a transaction or a
//! savepoint) whose future is dropped after its first poll may or may not
//! have run: the driver may have sent `BEGIN`, `SAVEPOINT`, `COMMIT`,
//! `RELEASE` or `ROLLBACK [TO]` without its answer arriving. Neither
//! guess repairs that. Rolling back "just in case" fails where nothing
//! is open (SQLite refuses `ROLLBACK` outside a transaction, every engine
//! refuses `ROLLBACK TO` an unknown savepoint), which would leave the
//! connection dirty for good; doing nothing lets later statements run
//! inside an untracked transaction, which a later `BEGIN` commits on
//! MySQL.
//!
//! So the connection is poisoned (`asynchronous::TxConnection::poison`), as an
//! interrupted advisory-lock operation poisons it: every later statement,
//! and `clean`, fails with [`TxError::Poisoned`], and pools discard the
//! connection, which ends the session and with it any transaction the
//! server still holds. A cancelled `COMMIT` is never retried; whether it
//! committed is unknown, and the poisoned connection cannot tell.
//!
//! Sync transactions, and async ones on a sync connection
//! (`asynchronous::Blocking`) or the in-memory database, answer
//! in their first poll and so cannot be cancelled midway.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
mod gate;
mod state;
#[cfg(feature = "sync")]
pub(crate) mod sync;
#[cfg(all(test, any(feature = "sync", feature = "async")))]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::TxError;
use crate::ir::TxStatement;
pub use crate::ir::{IsolationLevel, TxAccess, TxOptions};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::observe::TransactionStep;

#[cfg(feature = "async")]
pub(crate) use asynchronous::InFlight;
pub use gate::{Admitted, Gate, Reading, Running};
pub use state::{OwedRollback, PendingRollback, TxSlot};

/// The statement that ends a transaction (`depth == 0`) or savepoint.
pub fn rollback_to(depth: u32) -> TxStatement {
    match depth {
        0 => TxStatement::Rollback,
        d => TxStatement::RollbackToSavepoint(d),
    }
}

/// How a transaction or savepoint ends.
#[cfg(any(feature = "sync", feature = "async"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finish {
    /// `COMMIT`, or releasing the savepoint.
    Commit,
    /// `ROLLBACK`, or rolling back to the savepoint.
    Rollback,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl From<Finish> for TransactionStep {
    fn from(finish: Finish) -> Self {
        match finish {
            Finish::Commit => Self::Commit,
            Finish::Rollback => Self::Rollback,
        }
    }
}

/// The statement that ends a transaction (`depth == 0`) or savepoint as
/// `finish` says.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) fn finish_statement(finish: Finish, depth: u32) -> TxStatement {
    match (finish, depth) {
        (Finish::Commit, 0) => TxStatement::Commit,
        (Finish::Commit, d) => TxStatement::ReleaseSavepoint(d),
        (Finish::Rollback, d) => rollback_to(d),
    }
}

/// The statement that opens a transaction (`depth == 0`) or savepoint.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) fn open_statement<E: From<TxError>>(
    depth: u32,
    options: TxOptions,
) -> Result<TxStatement, E> {
    match depth {
        0 => Ok(TxStatement::Begin(options)),
        _ if !options.is_default() => Err(TxError::OptionsOnNested.into()),
        d => Ok(TxStatement::Savepoint(d)),
    }
}

/// The connection a transaction guard runs on.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) type TxConn<C> = <C as std::ops::Deref>::Target;
