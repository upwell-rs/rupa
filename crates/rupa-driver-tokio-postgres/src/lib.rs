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
//!
//! # Streaming
//!
//! [`PgExecutor`] and [`PgTx`] are `asynchronous::Portal`s, read through a
//! [`PgCursor`]. While one lives, the executor's other statements fail with
//! `TxError::Busy` without waiting; statements that passed their busy check
//! before it opened finish before it sends anything, so pipelining is kept.
//!
//! - **Batches inside a transaction** (`batches(n)`, `batched::<N>()` on a
//!   `select`) come from a server-side cursor: `DECLARE` once, `FETCH n`
//!   per batch, so only one batch is held at a time. A stream dropped
//!   before its last batch cannot await the `CLOSE`: the executor owes it,
//!   reports itself dirty, and sends it before its next statement (a commit
//!   or rollback closes the cursor itself).
//! - **Everything else**, one-row items and anything outside a transaction,
//!   is read from the wire as it arrives and grouped into batches on the
//!   client. PostgreSQL keeps no cursor outside a transaction, and rupa
//!   never opens one (nor a `WITH HOLD` cursor) for a stream. Dropped
//!   early, the rest of the result is still sent; the connection task
//!   discards it, and the next statement's answer follows it.
//!
//! A model with `#[loaded]` fields streams through a server-side cursor in
//! its read-only snapshot (or the caller's transaction), one batch at a
//! time. With `snapshot(false)` outside a transaction, the rest of the base
//! result is read into memory before the first loads run: see
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".

#![warn(missing_docs)]

mod array;
mod composite;
#[doc(hidden)]
pub mod cursor;
mod custom;
mod decode;
#[cfg(feature = "dynamic")]
mod driver;
#[cfg(feature = "async")]
mod executor;
#[cfg(feature = "async")]
#[cfg(feature = "migrations")]
mod migration_session;
#[cfg(feature = "pool")]
pub mod pool;
#[cfg(feature = "async")]
mod portal;
#[cfg(feature = "migration-protocol")]
#[doc(hidden)]
pub mod protocol;
mod set;
#[doc(hidden)]
pub mod shared;
#[cfg(feature = "async")]
mod statement;
#[cfg(test)]
mod test_util;

pub use array::{ArrayWriteError, MalformedArray};
pub use composite::{Malformed, WriteError};
pub use decode::ReadError;
#[cfg(feature = "dynamic")]
pub use driver::PgDriver;
#[cfg(feature = "async")]
pub use executor::{PgExecutor, PgTx};
#[cfg(feature = "pool")]
pub use pool::{PgConn, PgManager, PgPool, PgPoolTx};
#[cfg(feature = "async")]
pub use portal::PgCursor;
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};
pub use set::{MalformedBits, SetWriteError};
pub use shared::{PgError, STATEMENT_CACHE_CAPACITY, StatementCache};
