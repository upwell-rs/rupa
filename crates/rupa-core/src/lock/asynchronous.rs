//! Advisory locks on async transactions and connections, with the same
//! names as the [`sync`](super::sync) mode.

use std::future::Future;
use std::ops::Deref;

use super::{Locked, acquire_statement, acquired, answer, check, released};
use crate::error::TxError;
use crate::exec::AsyncExecutor;
use crate::ir::{LockScope, LockStatement, LockWait, Statement};
use crate::lock::LockKey;
use crate::query::Expect;
use crate::tx::{AsyncTransaction, AsyncTxConnection};

/// Runs `statement` on `executor` and returns its answer.
async fn run<E: AsyncExecutor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    statement: LockStatement,
) -> Result<Option<bool>, E::Error> {
    check(executor.dialect())?;

    let outcome = executor
        .execute(&Statement::Lock(statement), Expect::Exists)
        .await?;

    Ok(answer(outcome)?)
}

/// Takes `key` on `executor` for `scope`; `false` if `wait` is
/// [`LockWait::Try`] and another session holds it.
async fn acquire<E: AsyncExecutor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    key: LockKey,
    scope: LockScope,
    wait: LockWait,
) -> Result<bool, E::Error> {
    let answer = run(executor, acquire_statement(key, scope, wait)).await?;

    Ok(acquired(key, wait, answer)?)
}

/// Transaction-scoped advisory locks, on every async transaction (and
/// savepoint); see [`sync::Locking`](super::sync::Locking).
pub trait Locking: AsyncTransaction<Error: From<TxError>> {
    /// Takes `key`, waiting while another session holds it.
    fn lock(&self, key: LockKey) -> impl Future<Output = Result<Locked, Self::Error>> + Send {
        async move {
            acquire(self, key, LockScope::Transaction, LockWait::Block).await?;

            Ok(Locked { key })
        }
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<Option<Locked>, Self::Error>> + Send {
        async move {
            let taken = acquire(self, key, LockScope::Transaction, LockWait::Try).await?;

            Ok(taken.then_some(Locked { key }))
        }
    }
}

impl<T: AsyncTransaction<Error: From<TxError>>> Locking for T {}

/// Session-scoped advisory locks, on every async connection; see
/// [`sync::SessionLocking`](super::sync::SessionLocking).
pub trait SessionLocking: AsyncTxConnection {
    /// Takes `key`, waiting while another session holds it.
    fn lock_session(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<SessionLock<&Self>, Self::Error>> + Send {
        SessionLock::acquire(self, key)
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock_session(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<Option<SessionLock<&Self>>, Self::Error>> + Send {
        SessionLock::try_acquire(self, key)
    }
}

impl<C: AsyncTxConnection + ?Sized> SessionLocking for C {}

type Conn<C> = <C as Deref>::Target;
type ConnErr<C> = <Conn<C> as AsyncExecutor>::Error;

/// A session-scoped advisory lock on the async connection `C` holds; see
/// [`sync::SessionLock`](super::sync::SessionLock).
///
/// `Drop` cannot await: a guard dropped while held defers the release to
/// the connection ([`AsyncTxConnection::defer_unlock`]), which sends it
/// before its next statement. Prefer [`unlock`](Self::unlock).
#[must_use = "the lock is released when the guard is dropped"]
#[derive(Debug)]
pub struct SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    conn: C,
    key: LockKey,
    held: bool,
}

/// Defers the release of a lock whose acquisition did not complete, unless
/// [`disarm`](Self::disarm)ed: a cancelled acquisition may have taken it.
struct InFlight<'c, C: AsyncTxConnection + ?Sized> {
    conn: &'c C,
    key: LockKey,
    armed: bool,
}

impl<C: AsyncTxConnection + ?Sized> InFlight<'_, C> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl<C: AsyncTxConnection + ?Sized> Drop for InFlight<'_, C> {
    fn drop(&mut self) {
        if self.armed {
            self.conn.defer_unlock(self.key);
        }
    }
}

impl<C> SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    /// Takes `key` on `conn`, waiting while another session holds it.
    pub async fn acquire(conn: C, key: LockKey) -> Result<Self, ConnErr<C>> {
        Self::take(conn, key, LockWait::Block)
            .await
            .map(|guard| guard.expect("a blocking acquisition either takes the lock or fails"))
    }

    /// Takes `key` on `conn` if no other session holds it; `None` if one
    /// does.
    pub async fn try_acquire(conn: C, key: LockKey) -> Result<Option<Self>, ConnErr<C>> {
        Self::take(conn, key, LockWait::Try).await
    }

    async fn take(conn: C, key: LockKey, wait: LockWait) -> Result<Option<Self>, ConnErr<C>> {
        let in_flight = InFlight {
            conn: &*conn,
            key,
            armed: true,
        };
        let taken = acquire(&*conn, key, LockScope::Session, wait).await;

        in_flight.disarm();

        Ok(taken?.then(|| Self {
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

    /// Releases the lock now; see
    /// [`sync::SessionLock::unlock`](super::sync::SessionLock::unlock).
    pub async fn unlock(mut self) -> Result<(), ConnErr<C>> {
        let answer = run(&*self.conn, LockStatement::release(self.key)).await;

        self.held = false;

        let answer = answer.inspect_err(|_| self.conn.defer_unlock(self.key))?;

        Ok(released(self.key, answer)?)
    }
}

impl<C> Drop for SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    fn drop(&mut self) {
        if self.held {
            self.conn.defer_unlock(self.key);
        }
    }
}
