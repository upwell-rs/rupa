//! Synchronous RUPA executor on the [`postgres`] crate.
//!
//! - [`PgExecutor`] wraps one `postgres::Client`.
//! - With the `pool` feature, [`PgPool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `PgDriver` registers the driver as
//!   `postgres-sync` (see `rupa_core::registry`; select it with
//!   `driver = "postgres-sync"`, since the async driver is preferred for
//!   `postgres:` URLs).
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
//! [`PgExecutor`] is a [`TxConnection`] and [`Transactional`]: `begin`
//! returns a [`PgTx`], itself an executor, and `begin` on a `PgTx` opens a
//! savepoint. A `PgTx` dropped without `commit`/`rollback` rolls back
//! immediately. If that rollback fails (e.g. the connection broke), the
//! executor is marked dirty, and the rollback is retried before the next
//! statement.
//!
//! Advisory locks (`rupa_core::lock`) are PostgreSQL's own, keyed by two
//! `int4`s. A session-lock release the server refused (inside an aborted
//! transaction) stays owed and is sent after that transaction's rollback.
//! One whose answer was lost (the connection failed) poisons the executor:
//! every later statement fails with `TxError::Poisoned`, and a pool
//! discards it.
//!
//! # Sharing
//!
//! A `postgres::Client` runs one statement at a time through `&mut`, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`PgPool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`PgExecutor`] and [`PgTx`] are `sync::Portal`s; their [`PgCursor`]
//! holds the client's lock while it lives, and the executor's other
//! statements fail with `TxError::Busy` on any thread, without waiting;
//! statements that passed their busy check before the stream opened finish
//! first. Opening the stream reads the first row or batch, so the error of a
//! query that fails that early is the stream's first item.
//!
//! - **Batches inside a transaction** (`batches(n)`, `batched::<N>()` on a
//!   `select`) come from a server-side cursor: `DECLARE` once, `FETCH n`
//!   per batch, so only one batch is held at a time. The cursor is closed
//!   after the last batch, or in `Drop` when the stream is dropped earlier.
//! - **Everything else**, one-row items and anything outside a transaction,
//!   is read from the wire as it arrives and grouped into batches on the
//!   client. PostgreSQL keeps no cursor outside a transaction, and rupa
//!   never opens one (nor a `WITH HOLD` cursor) for a stream. Dropped
//!   early, the rest of the result is still sent; the client discards it
//!   before the next statement's answer.
//!
//! A model with `#[loaded]` fields streams through a server-side cursor in
//! its read-only snapshot (or the caller's transaction), one batch at a
//! time. With `snapshot(false)` outside a transaction, the rest of the base
//! result is read into memory before the first loads run: see
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".
//!
//! [`Transactional`]: rupa_core::sync::Transactional
//! [`TxConnection`]: rupa_core::sync::TxConnection

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
mod executor;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "pool")]
pub mod pool;
mod portal;
mod statement;

#[cfg(feature = "dynamic")]
pub use driver::PgDriver;
pub use executor::{PgExecutor, PgTx};
#[cfg(feature = "pool")]
pub use pool::{PgConn, PgManager, PgPool, PgPoolTx};
pub use portal::PgCursor;
pub use rupa_driver_tokio_postgres::{PgError, STATEMENT_CACHE_CAPACITY, StatementCache};
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};
