//! Glue for async driver pools built on `deadpool` (on tokio).

use std::error::Error as StdError;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use deadpool::managed::{Manager, Metrics, Object, Pool, PoolBuilder, PoolError, RecycleError};

use super::{PoolStatus, Pooled};
use crate::config::PoolConfig;
use crate::tx::AsyncTxConnection;

/// A `deadpool` builder for at most `max_size` connections, with `config`'s
/// timeouts, on tokio.
pub fn builder<M: Manager>(manager: M, config: &PoolConfig, max_size: u32) -> PoolBuilder<M> {
    Pool::builder(manager)
        .max_size(max_size as usize)
        .wait_timeout(config.acquire_timeout)
        .create_timeout(config.acquire_timeout)
        .runtime(deadpool::Runtime::Tokio1)
}

/// A connection checked out of a `deadpool` pool, returned to it when
/// dropped, unless it [owes a lock release, owes the rollback of a
/// transaction holding locks, or is
/// poisoned](AsyncTxConnection::owes_lock_release): then it is detached
/// from the pool and closed.
///
/// `deadpool` recycles a connection only when it is checked out again, so
/// one returned owing a release, or the rollback of a dropped transaction
/// that took a `lock`, would sit idle still holding an advisory lock no
/// other connection can take. Closing it ends the session, which frees the
/// lock; a poisoned connection could not be cleaned anyway. One that owes
/// only the rollback of a transaction without locks is returned and
/// cleaned on its next checkout, as before.
pub struct Checkout<M: Manager<Type: AsyncTxConnection>>(Option<Object<M>>);

impl<M: Manager<Type: AsyncTxConnection>> Checkout<M> {
    /// The `deadpool` object; dropping it returns the connection to the
    /// pool, dirty or not.
    pub fn into_object(mut self) -> Object<M> {
        self.0.take().expect("present until dropped")
    }
}

impl<M: Manager<Type: AsyncTxConnection>> Deref for Checkout<M> {
    type Target = M::Type;

    fn deref(&self) -> &M::Type {
        self.0.as_ref().expect("present until dropped")
    }
}

impl<M: Manager<Type: AsyncTxConnection>> DerefMut for Checkout<M> {
    fn deref_mut(&mut self) -> &mut M::Type {
        self.0.as_mut().expect("present until dropped")
    }
}

impl<M: Manager<Type: AsyncTxConnection + fmt::Debug>> fmt::Debug for Checkout<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Checkout").field(&**self).finish()
    }
}

impl<M: Manager<Type: AsyncTxConnection>> Drop for Checkout<M> {
    fn drop(&mut self) {
        if let Some(conn) = self.0.take()
            && conn.owes_lock_release()
        {
            drop(Object::take(conn));
        }
    }
}

/// Checks a connection out of `pool`. The manager's own errors are returned
/// as they are; pool failures (timeouts, a closed pool) are wrapped by `wrap`.
pub async fn get<M, E>(
    pool: &Pool<M>,
    wrap: impl FnOnce(Box<dyn StdError + Send + Sync>) -> E,
) -> Result<Pooled<Checkout<M>>, E>
where
    M: Manager<Error = E, Type: AsyncTxConnection>,
    E: StdError + Send + Sync + 'static,
{
    match pool.get().await {
        Ok(conn) => Ok(Pooled::new(Checkout(Some(conn)))),
        Err(PoolError::Backend(e)) => Err(e),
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
