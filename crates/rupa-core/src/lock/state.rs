//! The per-connection lock bookkeeping drivers embed.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{LockKey, answer};
use crate::dialect::DialectId;
use crate::error::{ResultError, TxError};
use crate::exec::{ExecError, Outcome};
use crate::ir::{LockAction, LockScope, LockStatement, LockWait, Statement, TxStatement};
use crate::row::ValueRows;
use crate::value::{SqlType, Value};

/// A connection's advisory-lock bookkeeping, for drivers to embed next to
/// [`PendingRollback`](crate::tx::PendingRollback). It does two things:
///
/// - **Owed releases.** A session lock guard dropped where it cannot do IO
///   (an async guard) calls
///   [`TxConnection::defer_unlock`](crate::sync::TxConnection::defer_unlock),
///   which records the release here ([`defer`](Self::defer)). The driver
///   sends owed releases right after any owed rollback, before the next
///   statement ([`flush`](Self::flush), or [`take`](Self::take) in async
///   code), and counts them in `is_dirty`.
/// - **Poisoning.** A lock operation whose outcome is unknown (cancelled
///   midway, or a release that failed) leaves the session's lock counts
///   unknown. [`poison`](Self::poison) marks the connection; from then on
///   [`usable`](Self::usable) and [`flush`](Self::flush) fail with
///   [`TxError::Poisoned`], so every statement does, `clean` does, and
///   pools discard the connection.
/// - **Transaction scope on engines without it.** Only PostgreSQL scopes
///   advisory locks to transactions. Elsewhere (MySQL's `GET_LOCK`, the
///   memory backend) a transaction-scoped lock is a session lock that this
///   state releases when its transaction or savepoint ends, as PostgreSQL
///   does: the driver calls [`before`](Self::before) and
///   [`Sending::after`] around every statement and
///   [`after_control`](Self::after_control) after every transaction-control
///   statement, then flushes. Such a lock is a counted session lock, so an
///   acquisition whose answer never arrives (its future was cancelled)
///   poisons the connection, as a session acquisition does.
/// - **Locks behind an owed rollback.** Transaction-scoped locks are
///   tracked on every engine (PostgreSQL drivers call `before`, `after` and
///   `after_control` too), so [`owes_release`](Self::owes_release) can tell
///   a dropped transaction that still holds locks until its rollback is
///   sent from one that holds none.
///
/// ```ignore
/// fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MyError> {
///     let conn = self.lock();
///     self.clean_on(&conn)?;              // owed rollback, then `self.locks.flush(..)`
///     let sending = self.locks.before(statement);
///     let result = self.run_on(&conn, statement, expect);
///     sending.after(result)
/// }
/// ```
///
/// Its lock is held only for bookkeeping, never across IO.
#[derive(Debug)]
pub struct LockState {
    emulated: bool,
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// Whether a transaction is open, and the depth of its innermost
    /// savepoint (`0`: the transaction itself).
    open: bool,
    depth: u32,
    /// Transaction-scoped locks, with the depth they were taken at. Only
    /// emulated ones are released when they end; PostgreSQL's are
    /// forgotten.
    held: Vec<(u32, LockKey)>,
    /// Releases to send before the next statement.
    owed: VecDeque<LockKey>,
    /// Whether the session's lock holds are unknown.
    poisoned: bool,
}

impl LockState {
    /// The bookkeeping for a connection in `dialect`. Transaction scope is
    /// emulated everywhere but PostgreSQL.
    pub fn new(dialect: DialectId) -> Self {
        Self {
            emulated: dialect != DialectId::Postgres,
            inner: Mutex::default(),
        }
    }

    /// The state, for bookkeeping only. A panic while it is held leaves
    /// plain data behind, so a poisoned lock is still usable.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a release of `key` to send before the next statement.
    pub fn defer(&self, key: LockKey) {
        self.inner().owed.push_back(key);
    }

    /// Whether a release is owed, or the connection is poisoned: either
    /// way it needs `clean`.
    pub fn is_pending(&self) -> bool {
        let inner = self.inner();

        inner.poisoned || !inner.owed.is_empty()
    }

    /// Whether the connection must not sit idle in a pool, where it would
    /// keep holding a lock until its next checkout: it [is
    /// pending](Self::is_pending), or `rollback_owed` (a dropped
    /// transaction's rollback has not been sent) while that transaction
    /// holds transaction-scoped locks. A rollback owed by a transaction
    /// that holds none is not a reason.
    pub fn owes_release(&self, rollback_owed: bool) -> bool {
        let inner = self.inner();

        inner.poisoned || !inner.owed.is_empty() || (rollback_owed && !inner.held.is_empty())
    }

    /// Marks the session's lock holds as unknown; see the type docs.
    pub fn poison(&self) {
        self.inner().poisoned = true;
    }

    /// Whether [`poison`](Self::poison) was called.
    pub fn is_poisoned(&self) -> bool {
        self.inner().poisoned
    }

    /// `Err(TxError::Poisoned)` once the connection is poisoned. Drivers
    /// check it before every statement.
    pub fn usable(&self) -> Result<(), TxError> {
        if self.is_poisoned() {
            Err(TxError::Poisoned)
        } else {
            Ok(())
        }
    }

    /// Takes the next owed release. Send its
    /// [`statement`](OwedRelease::statement), then mark it
    /// [`sent`](OwedRelease::sent); dropped unsent (the send failed or was
    /// cancelled), it poisons the connection, as the release may or may not
    /// have happened.
    pub fn take(&self) -> Option<OwedRelease<'_>> {
        let key = self.inner().owed.pop_front()?;

        Some(OwedRelease {
            state: self,
            key,
            sent: false,
        })
    }

    /// The answer to `statement` when the engine reported a lock timeout as
    /// an error (PostgreSQL's `lock_timeout`, SQLSTATE `55P03`): `false`,
    /// if `statement` is an acquisition with a timeout. Drivers map that
    /// error through it, so a timeout is
    /// [`TxError::LockTimeout`](crate::error::TxError::LockTimeout) on
    /// every engine.
    pub fn timed_out(statement: &Statement) -> Option<Outcome> {
        let Statement::Lock(LockStatement {
            action:
                LockAction::Acquire {
                    wait: LockWait::Timeout(_),
                    ..
                },
            ..
        }) = statement
        else {
            return None;
        };

        Some(Outcome::Rows(Box::new(ValueRows::new(vec![vec![
            Value::Bool(false),
        ]]))))
    }

    /// The statement that releases `key`; its result is irrelevant.
    pub fn release(key: LockKey) -> Statement {
        Statement::Lock(LockStatement::release(key))
    }

    /// Sends every owed release through `send`. Fails with
    /// [`TxError::Poisoned`] on a poisoned connection. A send that fails
    /// stops the flush: refused by the database, the release stays owed
    /// (first); with its answer lost, it poisons the connection.
    pub fn flush<E: ExecError + From<TxError>>(
        &self,
        mut send: impl FnMut(&Statement) -> Result<(), E>,
    ) -> Result<(), E> {
        self.usable()?;

        while let Some(owed) = self.take() {
            match send(&owed.statement()) {
                Ok(()) => owed.sent(),
                Err(e) => {
                    owed.failed(&e);

                    return Err(e);
                }
            }
        }

        Ok(())
    }

    /// [`flush`](Self::flush) after a transaction-control statement that
    /// succeeded: the transaction did end, so a failed release must not
    /// report it as failed. The release stays owed or the connection is
    /// poisoned, and either way the connection stays dirty, so its pool
    /// cleans or discards it.
    pub fn flush_after_control<E: ExecError + From<TxError>>(
        &self,
        send: impl FnMut(&Statement) -> Result<(), E>,
    ) {
        let _dirty_on_failure = self.flush(send);
    }

    /// Call before sending `statement`, and pass its result to
    /// [`Sending::after`]. Dropping the [`Sending`] of an emulated
    /// transaction-scoped acquisition without an answer (its future was
    /// cancelled) [poisons](Self::poison) the connection: the lock may or
    /// may not have been taken, and releasing it on a guess could drop a
    /// session's own hold of the same key.
    pub fn before<'s>(&'s self, statement: &'s Statement) -> Sending<'s> {
        Sending {
            state: self,
            statement,
            emulated: self.emulated && transaction_acquire(statement).is_some(),
        }
    }

    /// Records the answer to a transaction-scoped acquisition of `key`: an
    /// acquired lock is held until its transaction or savepoint ends. An
    /// emulated one is released then, or at once outside a transaction, as
    /// PostgreSQL's would be.
    fn answered<E: From<ResultError>>(
        &self,
        key: LockKey,
        result: Result<Outcome, E>,
    ) -> Result<Outcome, E> {
        let acquired = result.and_then(|outcome| Ok(answer(outcome)?));
        let mut inner = self.inner();

        if let Ok(Some(true)) = acquired {
            if inner.open {
                let depth = inner.depth;

                inner.held.push((depth, key));
            } else if self.emulated {
                inner.owed.push_back(key);
            }
        }

        drop(inner);

        acquired.map(|answer| {
            let value = answer.map_or(Value::Null(SqlType::Bool), Value::Bool);

            Outcome::Rows(Box::new(ValueRows::new(vec![vec![value]])))
        })
    }

    /// Call after `statement` succeeded. Locks emulated for a transaction or
    /// savepoint that just ended become owed releases; flush them next.
    pub fn after_control(&self, statement: &TxStatement) {
        let owe = self.emulated;
        let mut inner = self.inner();

        match *statement {
            TxStatement::Begin(_) => {
                inner.open = true;
                inner.depth = 0;
            }
            TxStatement::Savepoint(depth) => inner.depth = depth,
            TxStatement::ReleaseSavepoint(depth) => {
                for (at, _) in &mut inner.held {
                    if *at >= depth {
                        *at = depth.saturating_sub(1);
                    }
                }

                inner.depth = depth.saturating_sub(1);
            }
            TxStatement::RollbackToSavepoint(depth) => {
                inner.end(depth, owe);
                inner.depth = depth.saturating_sub(1);
            }
            TxStatement::Commit | TxStatement::Rollback => {
                inner.end(0, owe);
                inner.open = false;
                inner.depth = 0;
            }
        }
    }
}

/// The key of `statement` if it is a transaction-scoped acquisition.
fn transaction_acquire(statement: &Statement) -> Option<LockKey> {
    match statement {
        Statement::Lock(LockStatement {
            key,
            action:
                LockAction::Acquire {
                    scope: LockScope::Transaction,
                    ..
                },
        }) => Some(*key),
        _ => None,
    }
}

/// A statement being sent, from [`LockState::before`]: pass its result to
/// [`after`](Self::after).
#[must_use = "pass the statement's result to `after`; dropped unanswered, an emulated lock acquisition poisons the connection"]
#[derive(Debug)]
pub struct Sending<'s> {
    state: &'s LockState,
    statement: &'s Statement,
    /// Whether it is an emulated transaction-scoped acquisition, whose
    /// answer must arrive.
    emulated: bool,
}

impl Sending<'_> {
    /// Call with the result of sending the statement. Records a
    /// transaction-scoped lock that was acquired, and poisons the connection
    /// if an emulated acquisition lost its answer; returns the result, the
    /// answer to a transaction-scoped acquisition normalized to a boolean.
    pub fn after<E: ExecError>(mut self, result: Result<Outcome, E>) -> Result<Outcome, E> {
        let key = transaction_acquire(self.statement);

        // A lost answer leaves an emulated lock unknown: the drop poisons.
        self.emulated = self.emulated && result.as_ref().is_err_and(ExecError::outcome_unknown);

        match key {
            Some(key) => self.state.answered(key, result),
            None => result,
        }
    }
}

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        if self.emulated {
            self.state.poison();
        }
    }
}

/// An owed release taken from a [`LockState`]: dropped before it is marked
/// [`sent`](Self::sent), it poisons the connection.
#[must_use = "an owed release dropped unsent poisons the connection"]
#[derive(Debug)]
pub struct OwedRelease<'s> {
    state: &'s LockState,
    key: LockKey,
    sent: bool,
}

impl OwedRelease<'_> {
    /// The lock to release.
    pub fn key(&self) -> LockKey {
        self.key
    }

    /// The statement that releases it.
    pub fn statement(&self) -> Statement {
        LockState::release(self.key)
    }

    /// The release was sent and answered.
    pub fn sent(mut self) {
        self.sent = true;
    }

    /// Sending the release failed with `error`. Refused by the database,
    /// it is owed again, first; with its answer lost, it poisons the
    /// connection.
    pub fn failed(mut self, error: &impl ExecError) {
        if !error.outcome_unknown() {
            self.state.inner().owed.push_front(self.key);
            self.sent = true;
        }
    }
}

impl Drop for OwedRelease<'_> {
    fn drop(&mut self) {
        if !self.sent {
            self.state.poison();
        }
    }
}

impl Inner {
    /// Ends every lock taken at `depth` or deeper, owing its release if
    /// `owe` (the lock is emulated).
    fn end(&mut self, depth: u32, owe: bool) {
        let owed = &mut self.owed;

        self.held.retain(|&(at, key)| {
            let ended = at >= depth;

            if ended && owe {
                owed.push_back(key);
            }

            !ended
        });
    }
}
