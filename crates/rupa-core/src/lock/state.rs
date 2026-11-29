//! The per-connection lock bookkeeping drivers embed.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{LockKey, answer};
use crate::dialect::DialectId;
use crate::error::ResultError;
use crate::exec::Outcome;
use crate::ir::{LockAction, LockScope, LockStatement, Statement, TxStatement};
use crate::row::ValueRows;
use crate::value::{SqlType, Value};

/// A connection's advisory-lock bookkeeping, for drivers to embed next to
/// [`PendingRollback`](crate::tx::PendingRollback). It does two things:
///
/// - **Owed releases.** A session lock guard dropped where it cannot do IO
///   (an async guard) calls
///   [`TxConnection::defer_unlock`](crate::tx::TxConnection::defer_unlock),
///   which records the release here ([`defer`](Self::defer)). The driver
///   sends owed releases right after any owed rollback, before the next
///   statement ([`flush`](Self::flush), or [`take`](Self::take) and
///   [`restore`](Self::restore) in async code), and counts them in
///   `is_dirty`.
/// - **Transaction scope on engines without it.** Only PostgreSQL scopes
///   advisory locks to transactions. Elsewhere (MySQL's `GET_LOCK`, the
///   memory backend) a transaction-scoped lock is a session lock that this
///   state releases when its transaction or savepoint ends, as PostgreSQL
///   does: the driver calls [`before`](Self::before) and
///   [`after`](Self::after) around every statement and
///   [`after_control`](Self::after_control) after every transaction-control
///   statement, then flushes.
///
/// ```ignore
/// fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MyError> {
///     let conn = self.lock();
///     self.clean_on(&conn)?;              // owed rollback, then `self.locks.flush(..)`
///     self.locks.before(statement);
///     let result = self.run_on(&conn, statement, expect);
///     self.locks.after(statement, result)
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
    /// Emulated transaction-scoped locks, with the depth they were taken at.
    held: Vec<(u32, LockKey)>,
    /// Releases to send before the next statement.
    owed: VecDeque<LockKey>,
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

    /// Whether a release is owed.
    pub fn is_pending(&self) -> bool {
        !self.inner().owed.is_empty()
    }

    /// Takes the next owed release. Send it as
    /// [`release`](Self::release)`(key)`, and [`restore`](Self::restore) it
    /// if that fails.
    pub fn take(&self) -> Option<LockKey> {
        self.inner().owed.pop_front()
    }

    /// Puts back a release [`take`](Self::take) returned that could not be
    /// sent, to be sent first next time.
    pub fn restore(&self, key: LockKey) {
        self.inner().owed.push_front(key);
    }

    /// The statement that releases `key`; its result is irrelevant.
    pub fn release(key: LockKey) -> Statement {
        Statement::Lock(LockStatement::release(key))
    }

    /// Sends every owed release through `send`, stopping at the first
    /// failure, which stays owed.
    pub fn flush<E>(&self, mut send: impl FnMut(&Statement) -> Result<(), E>) -> Result<(), E> {
        while let Some(key) = self.take() {
            if let Err(e) = send(&Self::release(key)) {
                self.restore(key);

                return Err(e);
            }
        }

        Ok(())
    }

    /// Call before sending `statement`. An emulated transaction-scoped lock
    /// is recorded before it is sent, so a lock whose answer never arrives
    /// (its future was cancelled) is still released when the transaction
    /// ends.
    pub fn before(&self, statement: &Statement) {
        let Some(key) = self.emulated_acquire(statement) else {
            return;
        };
        let mut inner = self.inner();

        if inner.open {
            let depth = inner.depth;

            inner.held.push((depth, key));
        }
    }

    /// Call with the result of sending `statement`. Forgets an emulated
    /// lock that was not acquired; one acquired outside a transaction is
    /// released at once, as PostgreSQL's would be.
    pub fn after<E: From<ResultError>>(
        &self,
        statement: &Statement,
        result: Result<Outcome, E>,
    ) -> Result<Outcome, E> {
        let Some(key) = self.emulated_acquire(statement) else {
            return result;
        };
        let acquired = result.and_then(|outcome| Ok(answer(outcome)?));
        let mut inner = self.inner();

        match (&acquired, inner.open) {
            (Ok(Some(true)), true) => {}
            (Ok(Some(true)), false) => inner.owed.push_back(key),
            (_, true) => {
                if let Some(at) = inner.held.iter().rposition(|(_, held)| *held == key) {
                    inner.held.remove(at);
                }
            }
            (_, false) => {}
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
        if !self.emulated {
            return;
        }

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
                inner.end(depth);
                inner.depth = depth.saturating_sub(1);
            }
            TxStatement::Commit | TxStatement::Rollback => {
                inner.end(0);
                inner.open = false;
                inner.depth = 0;
            }
        }
    }

    /// The key of `statement` if it is an emulated transaction-scoped
    /// acquisition.
    fn emulated_acquire(&self, statement: &Statement) -> Option<LockKey> {
        match statement {
            Statement::Lock(LockStatement {
                key,
                action:
                    LockAction::Acquire {
                        scope: LockScope::Transaction,
                        ..
                    },
            }) if self.emulated => Some(*key),
            _ => None,
        }
    }
}

impl Inner {
    /// Owes a release of every lock taken at `depth` or deeper.
    fn end(&mut self, depth: u32) {
        let mut kept = Vec::with_capacity(self.held.len());

        for (at, key) in self.held.drain(..) {
            if at >= depth {
                self.owed.push_back(key);
            } else {
                kept.push((at, key));
            }
        }

        self.held = kept;
    }
}
