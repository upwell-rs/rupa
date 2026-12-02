//! Async RUPA executor on [`tokio_postgres`].
//!
//! - [`PgExecutor`] wraps one `tokio_postgres::Client`.
//! - With the `pool` feature, `PgPool` pools them (on `deadpool`).
//! - With the `dynamic` feature, `PgDriver` registers the driver for
//!   `postgres:` URLs (see `rupa_core::registry`).
//! - With `tls-rustls`, `PgPool::connect` negotiates TLS on rustls as the
//!   URL's `sslmode` asks.
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - server-side prepared statements, by SQL text, per connection
//!   ([`StatementCache`], [`STATEMENT_CACHE_CAPACITY`] by default; see
//!   [`PgExecutor::with_statement_cache_size`]). A cached query costs one
//!   round trip instead of two.
//!
//! # Transactions
//!
//! [`PgExecutor`] is an `asynchronous::TxConnection` and `asynchronous::Transactional`:
//! `begin` returns a [`PgTx`], itself an executor, and `begin` on a `PgTx` opens a savepoint.
//! Rust has no async `Drop`, so a `PgTx` dropped without `commit`/`rollback`
//! cannot roll back on the spot. Instead it marks the executor dirty, and the
//! rollback is sent before the connection's next statement; `PgPool` closes a
//! connection returned with its transaction still open, so its locks end
//! with the session.
//!
//! Advisory locks (`rupa_core::lock`) are PostgreSQL's own, keyed by two
//! `int4`s. A dropped async session lock guard is released the same way as
//! a dropped transaction is rolled back: before the next statement, after
//! any owed rollback.

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
#[cfg(feature = "async")]
mod executor;
#[cfg(feature = "migrations")]
mod migration_session;
#[cfg(feature = "pool")]
pub mod pool;
#[cfg(feature = "migration-protocol")]
#[doc(hidden)]
pub mod protocol;
#[doc(hidden)]
pub mod shared;

#[cfg(feature = "dynamic")]
pub use driver::PgDriver;
#[cfg(feature = "async")]
pub use executor::{PgExecutor, PgTx};
#[cfg(feature = "pool")]
pub use pool::{PgConn, PgManager, PgPool, PgPoolTx};
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};
pub use shared::{PgError, STATEMENT_CACHE_CAPACITY, StatementCache};
