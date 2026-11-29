//! Advisory locks on sync transactions and connections. The async mode,
//! [`asynchronous`](super::asynchronous), has the same names.

use std::ops::Deref;

use super::{Locked, acquire_statement, acquired, answer, check, released};
use crate::error::TxError;
use crate::exec::Executor;
use crate::ir::{LockScope, LockStatement, LockWait, Statement};
use crate::lock::LockKey;
use crate::query::Expect;
use crate::tx::{Transaction, TxConnection};

/// Runs `statement` on `executor` and returns its answer.
fn run<E: Executor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    statement: LockStatement,
) -> Result<Option<bool>, E::Error> {
    check(executor.dialect())?;

    let outcome = executor.execute(&Statement::Lock(statement), Expect::Exists)?;

    Ok(answer(outcome)?)
}

/// Takes `key` on `executor` for `scope`; `false` if `wait` is
/// [`LockWait::Try`] and another session holds it.
fn acquire<E: Executor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    key: LockKey,
    scope: LockScope,
    wait: LockWait,
) -> Result<bool, E::Error> {
    let answer = run(executor, acquire_statement(key, scope, wait))?;

    Ok(acquired(key, wait, answer)?)
}

/// Transaction-scoped advisory locks, on every transaction (and savepoint).
///
/// A lock is held until the transaction ends, by commit, rollback or drop,
/// or until the savepoint it was taken in is rolled back. Holding it again in
/// the same transaction succeeds at once. See the [module docs](super) for
/// how each engine implements it.
pub trait Locking: Transaction<Error: From<TxError>> {
    /// Takes `key`, waiting while another session holds it.
    fn lock(&self, key: LockKey) -> Result<Locked, Self::Error> {
        acquire(self, key, LockScope::Transaction, LockWait::Block)?;

        Ok(Locked { key })
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock(&self, key: LockKey) -> Result<Option<Locked>, Self::Error> {
        let taken = acquire(self, key, LockScope::Transaction, LockWait::Try)?;

        Ok(taken.then_some(Locked { key }))
    }
}

impl<T: Transaction<Error: From<TxError>>> Locking for T {}

/// Session-scoped advisory locks, on every connection.
///
/// The guard holds the lock across transactions, until it is unlocked or
/// dropped (or the connection closes). Take session locks on a single
/// connection, never on a pool, whose next statement may run elsewhere.
pub trait SessionLocking: TxConnection {
    /// Takes `key`, waiting while another session holds it.
    fn lock_session(&self, key: LockKey) -> Result<SessionLock<&Self>, Self::Error> {
        SessionLock::acquire(self, key)
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock_session(&self, key: LockKey) -> Result<Option<SessionLock<&Self>>, Self::Error> {
        SessionLock::try_acquire(self, key)
    }
}

impl<C: TxConnection + ?Sized> SessionLocking for C {}

type Conn<C> = <C as Deref>::Target;
type ConnErr<C> = <Conn<C> as Executor>::Error;

/// A session-scoped advisory lock on the connection `C` holds: `&Conn` when
/// borrowed, or an owning handle (a `Box`, a pooled connection).
///
/// Released when dropped; if that fails, the release is deferred to the
/// connection ([`TxConnection::defer_unlock`]).
#[must_use = "the lock is released when the guard is dropped"]
#[derive(Debug)]
pub struct SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    conn: C,
    key: LockKey,
    held: bool,
}

impl<C> SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    /// Takes `key` on `conn`, waiting while another session holds it.
    pub fn acquire(conn: C, key: LockKey) -> Result<Self, ConnErr<C>> {
        acquire(&*conn, key, LockScope::Session, LockWait::Block)?;

        Ok(Self {
            conn,
            key,
            held: true,
        })
    }

    /// Takes `key` on `conn` if no other session holds it; `None` if one
    /// does.
    pub fn try_acquire(conn: C, key: LockKey) -> Result<Option<Self>, ConnErr<C>> {
        let taken = acquire(&*conn, key, LockScope::Session, LockWait::Try)?;

        Ok(taken.then(|| Self {
            conn,
            key,
            held: true,
        }))
    }

    /// The lock that is held.
    pub fn key(&self) -> LockKey {
        self.key
    }

    /// The connection holding the lock.
    pub fn connection(&self) -> &Conn<C> {
        &self.conn
    }

    /// Releases the lock now. Fails with [`TxError::LockNotHeld`] if the
    /// session no longer held it (it was released through the driver's own
    /// API); a release that could not be sent is deferred to the connection.
    pub fn unlock(mut self) -> Result<(), ConnErr<C>> {
        self.held = false;

        let answer = run(&*self.conn, LockStatement::release(self.key)).inspect_err(|_| {
            self.conn.defer_unlock(self.key);
        })?;

        Ok(released(self.key, answer)?)
    }
}

impl<C> Drop for SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    fn drop(&mut self) {
        if self.held && run(&*self.conn, LockStatement::release(self.key)).is_err() {
            self.conn.defer_unlock(self.key);
        }
    }
}
