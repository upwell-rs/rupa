//! Connection pools, as seen by rupa.
//!
//! rupa doesn't implement pooling itself: each driver crate wraps an
//! established pool (`r2d2` for sync drivers, `deadpool` for async ones)
//! behind its `pool` cargo feature, and implements its mode's `Pool`
//! (`sync::Pool` or `asynchronous::Pool`) for it, plus the executor traits
//! through [`pool_executor!`](crate::pool_executor).
//! A pool is then a [`Connection`](crate::connection::Connection) like any
//! other:
//!
//! - every statement runs on a connection checked out for it, so
//!   `query.execute(&pool)` and repositories over the pool need no lock;
//! - **owned transactions** (`pool.begin()?`): an `OwnedTx` that holds its
//!   pooled connection, so it is `'static` and can live in a request scope.
//!   Dropping one returns the connection to the pool;
//! - **streamed results** (`query.execute(&pool)` on a streamed query): the
//!   result checks a connection out on its first read and owns it, so it is
//!   never `Busy`; a stream holds its pool connection until it's dropped.
//!   It reads as it would on that connection outside a transaction (on
//!   PostgreSQL, lazily, with batches grouped on the client); for one
//!   consistent snapshot, stream in a transaction;
//! - `begin_with_security`, statically gated like every transactional
//!   executor's;
//! - type erasure, through `Database::new` (feature `dynamic`).
//!
//! # Dirty connections
//!
//! A connection whose async transaction was dropped while open owes a
//! rollback (`asynchronous::TxConnection::is_dirty`).
//! Drop cannot await that rollback, and an idle connection with an open
//! transaction keeps its row locks and snapshot, so the `deadpool` pools
//! close such a connection when it is returned (`deadpool::Checkout`, with
//! the `deadpool` feature), as they do one
//! that owes a lock release or holds a migration run's session state. The
//! one exception is in-memory SQLite, whose single connection is the
//! database: it is kept and cleaned on its next checkout. Sync pools on
//! `r2d2` roll a returned connection back at once, and close it if that
//! fails or it holds migration state.
//!
//! # Sync pools in async code
//!
//! `asynchronous::Blocking<P>` (features `sync` and `async`) turns a
//! `sync::Pool` into an `asynchronous::Pool` whose futures complete
//! immediately (the calling thread blocks while waiting for a connection and
//! while statements run), as `Blocking<E>` does for one executor.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
mod checkout;
#[cfg(feature = "deadpool")]
pub mod deadpool;
#[cfg(feature = "r2d2")]
pub mod r2d2;
#[cfg(feature = "sync")]
pub(crate) mod sync;

use std::fmt;
use std::ops::{Deref, DerefMut};

use crate::exec::Engine;

#[cfg(feature = "async")]
#[doc(hidden)]
pub use asynchronous::{begin_async, execute_async, execute_bound_async, run_async};
pub use checkout::CheckoutError;
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use sync::{begin, execute, execute_bound, run};

/// A snapshot of a pool's occupancy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PoolStatus {
    /// The most connections the pool will open.
    pub max_size: u32,
    /// Connections currently open (idle or in use).
    pub size: u32,
    /// Open connections not in use.
    pub idle: u32,
}

impl PoolStatus {
    /// A snapshot of a pool with `size` open connections, `idle` of them not
    /// in use, out of at most `max_size`; for a third-party
    /// `Pool`.
    ///
    /// ```
    /// use rupa_core::PoolStatus;
    ///
    /// let status = PoolStatus::new(10, 4, 1);
    ///
    /// assert_eq!(status.in_use(), 3);
    /// assert_eq!(status.idle(2).in_use(), 2);
    /// ```
    pub fn new(max_size: u32, size: u32, idle: u32) -> Self {
        Self {
            max_size,
            size,
            idle,
        }
    }

    /// Sets [`max_size`](Self::max_size).
    pub fn max_size(mut self, n: u32) -> Self {
        self.max_size = n;
        self
    }

    /// Sets [`size`](Self::size).
    pub fn size(mut self, n: u32) -> Self {
        self.size = n;
        self
    }

    /// Sets [`idle`](Self::idle).
    pub fn idle(mut self, n: u32) -> Self {
        self.idle = n;
        self
    }

    /// Connections currently checked out.
    pub fn in_use(&self) -> u32 {
        self.size.saturating_sub(self.idle)
    }
}

/// Implements the executor traits of a pool type through its `sync::Pool` or
/// `asynchronous::Pool` implementation: statements run on a checked-out connection,
/// transactions own one, and streamed results check one out for as long as
/// they live (the mode's `PoolCursor`), so the pool is a `Portal`. The pool
/// type holds its dialect at `$dialect`.
///
/// ```ignore
/// rupa_core::pool_executor!(sync, [] SqlitePool, |pool| &pool.dialect);
/// rupa_core::pool_executor!(async, [DB: Backend] SqlxPool<DB>, |pool| &pool.dialect);
/// ```
#[macro_export]
macro_rules! pool_executor {
    (sync, [$($generics:tt)*] $pool:ty, |$this:ident| $dialect:expr) => {
        impl<$($generics)*> $crate::exec::Engine for $pool {
            type Mode = $crate::exec::Immediate;
        }

        impl<$($generics)*> $crate::sync::Executor for $pool {
            type Dialect = <<$pool as $crate::sync::Pool>::Conn as $crate::sync::Executor>::Dialect;
            type Error = <<$pool as $crate::sync::Pool>::Conn as $crate::sync::Executor>::Error;

            fn dialect(&self) -> &Self::Dialect {
                let $this = self;

                $dialect
            }

            fn execute(
                &self,
                statement: &$crate::ir::Statement,
                expect: $crate::query::Expect,
            ) -> ::core::result::Result<$crate::exec::Outcome, Self::Error> {
                $crate::pool::execute(self, statement, expect)
            }

            fn execute_bound(
                &self,
                bound: $crate::prepared::Bound<'_>,
                expect: $crate::query::Expect,
            ) -> ::core::result::Result<$crate::exec::Outcome, Self::Error> {
                $crate::pool::execute_bound(self, bound, expect)
            }

            fn run<R: $crate::query::QueryResult>(
                &self,
                query: $crate::query::Query<R>,
            ) -> ::core::result::Result<R, Self::Error> {
                $crate::pool::run(self, query)
            }

            fn portal(
                &self,
            ) -> ::core::option::Option<&dyn $crate::connection::DynPortal<$crate::exec::Immediate>> {
                ::core::option::Option::Some(self)
            }
        }

        impl<$($generics)*> $crate::sync::Transactional for $pool {
            type Tx<'t> = $crate::sync::OwnedTx<<$pool as $crate::sync::Pool>::Conn>;

            fn begin_with(
                &self,
                options: $crate::tx::TxOptions,
            ) -> ::core::result::Result<Self::Tx<'_>, Self::Error> {
                $crate::pool::begin(self, options)
            }
        }

        impl<$($generics)*> $crate::sync::Portal for $pool {
            type Cursor<'c>
                = $crate::sync::PoolCursor<'c, $pool>
            where
                Self: 'c;

            fn cursor<'c>(
                &'c self,
                statement: $crate::ir::Statement,
                expect: $crate::query::Expect,
                batch: ::core::option::Option<::core::num::NonZeroUsize>,
            ) -> ::core::result::Result<Self::Cursor<'c>, Self::Error> {
                ::core::result::Result::Ok($crate::sync::PoolCursor::new(self, statement, expect, batch))
            }

            fn snapshot_cursor<'c>(
                &'c self,
                statement: $crate::ir::Statement,
                expect: $crate::query::Expect,
                batch: ::core::option::Option<::core::num::NonZeroUsize>,
            ) -> ::core::result::Result<Self::Cursor<'c>, Self::Error> {
                ::core::result::Result::Ok(
                    $crate::sync::PoolCursor::new(self, statement, expect, batch).in_snapshot(),
                )
            }
        }
    };
    (async, [$($generics:tt)*] $pool:ty, |$this:ident| $dialect:expr) => {
        $crate::pool_executor!(@async [$($generics)*] $pool, |$this| $dialect, {
            fn portal(
                &self,
            ) -> ::core::option::Option<&dyn $crate::connection::DynPortal<$crate::exec::Awaited>> {
                ::core::option::Option::Some(self)
            }
        });

        impl<$($generics)*> $crate::asynchronous::Portal for $pool {
            type Cursor<'c>
                = $crate::asynchronous::PoolCursor<'c, $pool>
            where
                Self: 'c;

            fn cursor<'c>(
                &'c self,
                statement: $crate::ir::Statement,
                expect: $crate::query::Expect,
                batch: ::core::option::Option<::core::num::NonZeroUsize>,
            ) -> ::core::result::Result<Self::Cursor<'c>, Self::Error> {
                ::core::result::Result::Ok($crate::asynchronous::PoolCursor::new(self, statement, expect, batch))
            }

            fn snapshot_cursor<'c>(
                &'c self,
                statement: $crate::ir::Statement,
                expect: $crate::query::Expect,
                batch: ::core::option::Option<::core::num::NonZeroUsize>,
            ) -> ::core::result::Result<Self::Cursor<'c>, Self::Error> {
                ::core::result::Result::Ok(
                    $crate::asynchronous::PoolCursor::new(self, statement, expect, batch).in_snapshot(),
                )
            }
        }
    };
    (@async [$($generics:tt)*] $pool:ty, |$this:ident| $dialect:expr, {$($portal:tt)*}) => {
        impl<$($generics)*> $crate::exec::Engine for $pool {
            type Mode = $crate::exec::Awaited;
        }

        impl<$($generics)*> $crate::asynchronous::Executor for $pool {
            type Dialect = <<$pool as $crate::asynchronous::Pool>::Conn as $crate::asynchronous::Executor>::Dialect;
            type Error = <<$pool as $crate::asynchronous::Pool>::Conn as $crate::asynchronous::Executor>::Error;

            fn dialect(&self) -> &Self::Dialect {
                let $this = self;

                $dialect
            }

            fn execute(
                &self,
                statement: &$crate::ir::Statement,
                expect: $crate::query::Expect,
            ) -> impl ::core::future::Future<
                Output = ::core::result::Result<$crate::exec::Outcome, Self::Error>,
            > + ::core::marker::Send {
                $crate::pool::execute_async(self, statement, expect)
            }

            fn execute_bound(
                &self,
                bound: $crate::prepared::Bound<'_>,
                expect: $crate::query::Expect,
            ) -> impl ::core::future::Future<
                Output = ::core::result::Result<$crate::exec::Outcome, Self::Error>,
            > + ::core::marker::Send {
                $crate::pool::execute_bound_async(self, bound, expect)
            }

            fn run<R: $crate::query::QueryResult + ::core::marker::Send>(
                &self,
                query: $crate::query::Query<R>,
            ) -> impl ::core::future::Future<
                Output = ::core::result::Result<R, Self::Error>,
            > + ::core::marker::Send {
                $crate::pool::run_async(self, query)
            }

            $($portal)*
        }

        impl<$($generics)*> $crate::asynchronous::Transactional for $pool {
            type Tx<'t> = $crate::asynchronous::OwnedTx<<$pool as $crate::asynchronous::Pool>::Conn>;

            fn begin_with(
                &self,
                options: $crate::tx::TxOptions,
            ) -> impl ::core::future::Future<
                Output = ::core::result::Result<Self::Tx<'_>, Self::Error>,
            > + ::core::marker::Send {
                $crate::pool::begin_async(self, options)
            }
        }
    };
}

/// A connection checked out of a pool: the pool's guard type `G` (which
/// derefs to the driver's executor), usable as that executor.
///
/// Forwards its mode's executor and transaction traits, so
/// it is transactional exactly when the driver's connection is.
pub struct Pooled<G>(G);

impl<G> Pooled<G> {
    /// Wraps a pool guard.
    pub fn new(guard: G) -> Self {
        Self(guard)
    }

    /// The pool guard.
    pub fn into_inner(self) -> G {
        self.0
    }
}

impl<G: Deref> Deref for Pooled<G> {
    type Target = G::Target;
    fn deref(&self) -> &G::Target {
        &self.0
    }
}

impl<G: DerefMut> DerefMut for Pooled<G> {
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.0
    }
}

impl<G: Deref<Target: fmt::Debug>> fmt::Debug for Pooled<G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pooled").field(&&*self.0).finish()
    }
}

/// A pooled connection runs queries in its connection's mode.
impl<G: Deref<Target: Engine>> Engine for Pooled<G> {
    type Mode = <G::Target as Engine>::Mode;
}
