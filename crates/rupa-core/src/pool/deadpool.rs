//! Glue for async driver pools built on `deadpool` (on tokio).

#[cfg(test)]
mod tests;

use std::error::Error as StdError;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use deadpool::managed::{Manager, Metrics, Object, Pool, PoolBuilder, PoolError, RecycleError};

use super::{CheckoutError, PoolStatus, Pooled};
use crate::asynchronous::TxConnection;
use crate::config::PoolConfig;

/// A `deadpool` builder for at most `max_size` connections, with `config`'s
/// timeouts, on tokio.
pub fn builder<M: Manager>(manager: M, config: &PoolConfig, max_size: u32) -> PoolBuilder<M> {
    Pool::builder(manager)
        .max_size(max_size as usize)
        .wait_timeout(config.acquire_timeout)
        .create_timeout(config.acquire_timeout)
        .runtime(deadpool::Runtime::Tokio1)
}

/// What a [`Checkout`] does with a connection returned owing only the
/// rollback of a transaction without advisory locks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Retention {
    /// Close it. Kept idle, its open transaction would hold its row locks
    /// and snapshot until the connection happened to be checked out again.
    #[default]
    Close,
    /// Keep it, to be rolled back on its next checkout: for a pool whose
    /// only connection is the database itself (in-memory SQLite), where
    /// closing would lose every table.
    Keep,
}

/// A connection checked out of a `deadpool` pool, returned to it when
/// dropped unless it must not sit idle: then it is detached from the pool
/// and closed, which ends its session and with it its transaction and
/// locks.
///
/// It is closed when it [owes a lock release, owes the rollback of a
/// transaction holding locks, or is
/// poisoned](TxConnection::owes_lock_release), when it [holds session
/// state](TxConnection::holds_session_state) such as a migration
/// run's, and, unless its pool [keeps such connections](Retention::Keep),
/// when it [owes any rollback](TxConnection::is_dirty): a transaction
/// dropped or cancelled while open.
///
/// `deadpool` recycles a connection only when it is checked out again, so a
/// connection returned with an open transaction would hold that
/// transaction's row locks, snapshot and advisory locks for as long as it
/// stayed idle. Closing it costs a reconnect on a later checkout instead.
pub struct Checkout<M: Manager<Type: TxConnection>> {
    object: Option<Object<M>>,
    retention: Retention,
}

impl<M: Manager<Type: TxConnection>> Checkout<M> {
    /// The `deadpool` object; dropping it returns the connection to the
    /// pool, dirty or not.
    pub fn into_object(mut self) -> Object<M> {
        self.object.take().expect("present until dropped")
    }
}

impl<M: Manager<Type: TxConnection>> Deref for Checkout<M> {
    type Target = M::Type;

    fn deref(&self) -> &M::Type {
        self.object.as_ref().expect("present until dropped")
    }
}

impl<M: Manager<Type: TxConnection>> DerefMut for Checkout<M> {
    fn deref_mut(&mut self) -> &mut M::Type {
        self.object.as_mut().expect("present until dropped")
    }
}

impl<M: Manager<Type: TxConnection + fmt::Debug>> fmt::Debug for Checkout<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Checkout").field(&**self).finish()
    }
}

impl<M: Manager<Type: TxConnection>> Drop for Checkout<M> {
    fn drop(&mut self) {
        if let Some(conn) = self.object.take()
            && must_close(&*conn, self.retention)
        {
            drop(Object::take(conn));
        }
    }
}

/// Whether `conn`, returned to a pool with `retention`, must be closed
/// rather than kept idle.
fn must_close<C: TxConnection>(conn: &C, retention: Retention) -> bool {
    conn.owes_lock_release()
        || conn.holds_session_state()
        || (retention == Retention::Close && conn.is_dirty())
}

/// Checks a connection out of `pool`; returned owing any rollback, it is
/// closed ([`Retention::Close`]). The manager's own errors are returned as
/// they are; pool failures (timeouts, a closed pool) are wrapped by `wrap`.
///
/// The pool does not know its dialect, so a driver's `Pool::get` observes the
/// checkout itself, as [`Work::Checkout`](crate::observe::Work::Checkout).
pub async fn get<M, E>(
    pool: &Pool<M>,
    wrap: impl FnOnce(Box<dyn StdError + Send + Sync>) -> E,
) -> Result<Pooled<Checkout<M>>, E>
where
    M: Manager<Error = E, Type: TxConnection>,
    E: StdError + Send + Sync + 'static,
{
    get_with(pool, Retention::Close, wrap).await
}

/// Checks a connection out of `pool` like [`get`], with `retention`
/// deciding whether it is kept when returned owing only a lockless
/// rollback.
pub async fn get_with<M, E>(
    pool: &Pool<M>,
    retention: Retention,
    wrap: impl FnOnce(Box<dyn StdError + Send + Sync>) -> E,
) -> Result<Pooled<Checkout<M>>, E>
where
    M: Manager<Error = E, Type: TxConnection>,
    E: StdError + Send + Sync + 'static,
{
    match pool.get().await {
        Ok(object) => Ok(Pooled::new(Checkout {
            object: Some(object),
            retention,
        })),
        Err(PoolError::Backend(e)) => Err(e),
        Err(e @ PoolError::Timeout(_)) => Err(wrap(Box::new(CheckoutError::timed_out(e)))),
        Err(e @ PoolError::Closed) => Err(wrap(Box::new(CheckoutError::closed(e)))),
        Err(e) => Err(wrap(Box::new(e))),
    }
}

/// The occupancy of `pool`.
pub fn status<M: Manager>(pool: &Pool<M>) -> PoolStatus {
    let status = pool.status();
    let as_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);

    PoolStatus {
        max_size: as_u32(status.max_size),
        size: as_u32(status.size),
        idle: as_u32(status.available),
    }
}

/// When a recycled connection is too old or was idle too long to keep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Expiry {
    /// Discard connections idle for longer than this.
    pub idle_timeout: Option<Duration>,
    /// Discard connections older than this.
    pub max_lifetime: Option<Duration>,
}

impl Expiry {
    /// `config`'s idle timeout and maximum lifetime.
    pub fn from_config(config: &PoolConfig) -> Self {
        Self {
            idle_timeout: config.idle_timeout,
            max_lifetime: config.max_lifetime,
        }
    }

    /// `Err` if a connection with `metrics` must be discarded.
    pub fn check<E>(&self, metrics: &Metrics) -> Result<(), RecycleError<E>> {
        if self.max_lifetime.is_some_and(|max| metrics.age() > max) {
            return Err(RecycleError::message("connection reached max_lifetime"));
        }

        if self
            .idle_timeout
            .is_some_and(|max| metrics.last_used() > max)
        {
            return Err(RecycleError::message(
                "connection idle for longer than idle_timeout",
            ));
        }

        Ok(())
    }
}
