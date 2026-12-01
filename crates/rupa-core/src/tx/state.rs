//! The per-connection transaction state drivers embed: the rollback a
//! dropped transaction owes, whether the top-level transaction is open, and
//! whether a streamed result is reading.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use super::rollback_to;
use crate::error::TxError;
use crate::ir::TxStatement;
use crate::lock::LockState;

/// Bookkeeping for a deferred rollback, for drivers to embed. It is updated
/// through `&self`, without a lock, and publishes nothing but its own value,
/// so relaxed ordering suffices.
///
/// ```ignore
/// fn run(&self, ..) -> Result<Outcome, MyError> {
///     self.clean()?; // sends `self.pending.statement()` and clears it
///     ..
/// }
/// ```
#[derive(Debug)]
pub struct PendingRollback(AtomicU64);

impl PendingRollback {
    const NONE: u64 = u64::MAX;

    /// Records a rollback to `depth`. Several deferred rollbacks merge into
    /// the outermost one.
    pub fn defer(&self, depth: u32) {
        self.0.fetch_min(u64::from(depth), Ordering::Relaxed);
    }

    /// Whether a rollback is owed.
    pub fn is_pending(&self) -> bool {
        self.0.load(Ordering::Relaxed) != Self::NONE
    }

    /// The statement to send, if a rollback is owed. Call [`clear`](Self::clear)
    /// with it once it succeeded.
    pub fn statement(&self) -> Option<TxStatement> {
        let depth = self.0.load(Ordering::Relaxed);

        u32::try_from(depth).ok().map(rollback_to)
    }

    /// The owed rollback, for a driver whose cleanup can be cancelled (an
    /// async one): send its [`statement`](OwedRollback::statement), then mark
    /// it [`sent`](OwedRollback::sent) or [`failed`](OwedRollback::failed).
    /// It stays owed until marked sent, so a driver that shares a connection
    /// between tasks must serialize from here to the mark, and have other
    /// callers wait: two cleanups that both send it would name a savepoint
    /// the first one already released. Dropped unmarked (its future was
    /// cancelled), it poisons the connection through `locks`: the rollback
    /// may or may not have run, and sending it again could fail on that
    /// released savepoint, which aborts the transaction around it.
    pub fn owed<'s>(&'s self, locks: &'s LockState) -> Option<OwedRollback<'s>> {
        let statement = self.statement()?;

        Some(OwedRollback {
            pending: self,
            locks,
            statement,
            answered: false,
        })
    }

    /// Marks `sent`, a statement [`statement`](Self::statement) returned, as
    /// sent. A rollback to an outer depth deferred while it was in flight
    /// stays owed.
    pub fn clear(&self, sent: TxStatement) {
        let depth = match sent {
            TxStatement::Rollback => 0,
            TxStatement::RollbackToSavepoint(depth) => depth,
            _ => return,
        };

        // A failed exchange means an outer rollback was deferred meanwhile,
        // which must stay owed.
        let _ = self.0.compare_exchange(
            u64::from(depth),
            Self::NONE,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

/// An owed rollback being sent, from [`PendingRollback::owed`]: dropped
/// before it is marked [`sent`](Self::sent) or [`failed`](Self::failed), it
/// poisons the connection.
#[must_use = "an owed rollback dropped unanswered poisons the connection"]
#[derive(Debug)]
pub struct OwedRollback<'s> {
    pending: &'s PendingRollback,
    locks: &'s LockState,
    statement: TxStatement,
    answered: bool,
}

impl OwedRollback<'_> {
    /// The statement to send.
    pub fn statement(&self) -> TxStatement {
        self.statement
    }

    /// The rollback was sent and answered: it is no longer owed (unless an
    /// outer one was deferred meanwhile), and the locks it ended are
    /// forgotten or owed.
    pub fn sent(mut self) {
        self.answered = true;
        self.pending.clear(self.statement);
        self.locks.after_control(&self.statement);
    }

    /// The database refused the rollback: it stays owed.
    pub fn failed(mut self) {
        self.answered = true;
    }
}

impl Drop for OwedRollback<'_> {
    fn drop(&mut self) {
        if !self.answered {
            self.locks.poison();
        }
    }
}

impl Default for PendingRollback {
    fn default() -> Self {
        Self(AtomicU64::new(Self::NONE))
    }
}

/// How deep a connection's open transactions go, for drivers to embed and
/// return from each mode's `TxConnection::slot`: `0` with
/// none open, `n + 1` while the transaction or savepoint at depth `n` is.
///
/// A transaction or savepoint opens only at the innermost depth, one per
/// level: a second `BEGIN` would commit (MySQL) or join (Postgres) the
/// first, and two sibling savepoints would share one name, so either fails
/// with [`TxError::AlreadyOpen`].
#[derive(Debug, Default)]
pub struct TxSlot(AtomicU32);

impl TxSlot {
    /// Whether a top-level transaction is open.
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Acquire) > 0
    }

    /// Takes the level at `depth`, which must be the innermost one.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn claim(&self, depth: u32) -> Result<Claim<'_>, TxError> {
        self.0
            .compare_exchange(depth, depth + 1, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| TxError::AlreadyOpen)?;

        Ok(Claim { slot: self, depth })
    }

    /// Frees the level at `depth` once its transaction or savepoint ended.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn release(&self, depth: u32) {
        self.0.store(depth, Ordering::Release);
    }
}

/// A taken [`TxSlot`] level whose transaction or savepoint is still being
/// opened. Dropped, as when `BEGIN` failed or its future was cancelled, it
/// frees the level again.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) struct Claim<'s> {
    slot: &'s TxSlot,
    depth: u32,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl Claim<'_> {
    /// Hands the level to the opened transaction, which frees it when
    /// dropped.
    pub(crate) fn keep(self) {
        std::mem::forget(self);
    }
}

#[cfg(any(feature = "sync", feature = "async"))]
impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.slot.release(self.depth);
    }
}

/// Whether a streamed result is reading on a connection, for drivers to
/// embed: the busy contract of `Portal::rows`. While a result is open, every
/// other statement on the connection fails at once with [`TxError::Busy`]
/// instead of waiting on a lock the result holds, which would deadlock on
/// the same thread or task.
///
/// A driver calls [`check`](Self::check) before every statement, including
/// transaction-control and lock statements, and holds the [`Reading`] guard
/// [`enter`](Self::enter) returns in its cursor. The check is one atomic
/// load, with no allocation.
///
/// `check` then running the statement is check-then-act: on its own, the
/// slot cannot stop a statement that passed `check` from running while
/// another thread's cursor opens and reads. So a driver calls `check` and
/// runs the statement under the same connection lock that its cursor takes
/// `enter` under and holds while it reads: a statement either sees the slot
/// busy or finishes before the cursor opens. The one exception is a cursor
/// that copies its whole result when it opens, like the memory driver's
/// snapshot: it reads nothing from the connection afterwards, so a
/// statement that slips past `check` cannot interleave with it.
#[derive(Debug, Default)]
pub struct ReadSlot(AtomicBool);

impl ReadSlot {
    /// A connection with no result open.
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// `Err(TxError::Busy)` while a streamed result is open. Call it under
    /// the connection lock the statement then runs under; see the
    /// [type docs](Self).
    pub fn check(&self) -> Result<(), TxError> {
        match self.0.load(Ordering::Relaxed) {
            true => Err(TxError::Busy),
            false => Ok(()),
        }
    }

    /// Marks the connection busy until the returned guard is dropped;
    /// `Err(TxError::Busy)` if a result is open already.
    pub fn enter(&self) -> Result<Reading<'_>, TxError> {
        self.0
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| TxError::Busy)?;

        Ok(Reading(self))
    }

    /// Whether a streamed result is open.
    pub fn is_reading(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A streamed result reading on a connection, from [`ReadSlot::enter`]:
/// the connection is busy until it is dropped.
#[must_use = "the connection is busy only while the guard lives"]
#[derive(Debug)]
pub struct Reading<'s>(&'s ReadSlot);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::Release);
    }
}
