//! Synchronous RUPA executor on [`rusqlite`] (SQLite 3.38+).
//!
//! - [`SqliteExecutor`] wraps one `rusqlite::Connection`.
//! - With the `pool` feature, [`SqlitePool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `SqliteDriver` registers the driver for
//!   `sqlite:` URLs (see `rupa_core::registry`).
//!
//! # Storage formats
//!
//! SQLite has no date, UUID or JSON types; values are stored as text in
//! fixed formats, so that text order is value order:
//!
//! | value | stored as |
//! |---|---|
//! | `bool` | `INTEGER` 0/1 |
//! | `DateTime<Utc>` | `TEXT` `YYYY-MM-DDTHH:MM:SS.ffffffZ` (UTC, always 6 digits) |
//! | `NaiveDateTime` | `TEXT` `YYYY-MM-DDTHH:MM:SS.ffffff` |
//! | `NaiveDate` / `NaiveTime` | `TEXT` `YYYY-MM-DD` / `HH:MM:SS.ffffff` |
//! | `Uuid` | `TEXT`, hyphenated |
//! | JSON | `TEXT` |
//! | `Decimal<P, S>` (`decimal` feature) | `INTEGER`: the value times `10^S` (`P` at most 18) |
//!
//! A scaled integer keeps decimals exact and makes comparisons, ordering,
//! `UNIQUE` and `SUM` numeric. A decimal bound as a parameter is scaled by
//! its own scale, which a `Decimal<P, S>` always gives as `S`.
//!
//! Reading also accepts other common forms (space separator, offsets,
//! 16-byte UUID blobs).
//!
//! # Semantics
//!
//! [`SqliteExecutor::new`] enables `PRAGMA case_sensitive_like`, so `LIKE`
//! is case-sensitive as in Postgres, and `PRAGMA foreign_keys`, so
//! references are enforced (see [`SqliteExecutor::foreign_keys`]).
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - prepared statements, by SQL text, per connection (rusqlite's
//!   `prepare_cached`, an LRU of [`STATEMENT_CACHE_CAPACITY`] statements by
//!   default; see [`SqliteExecutor::set_statement_cache_size`]). A statement
//!   whose text was made at run time (`raw().ident(..)`,
//!   `raw().sql_unchecked(..)`) is prepared for its call alone and never
//!   enters it.
//!
//! # Transactions
//!
//! [`SqliteExecutor`] is a [`TxConnection`] and
//! [`Transactional`]: `begin` returns a [`SqliteTx`]; nested `begin` opens a
//! savepoint. A dropped `SqliteTx` rolls back immediately. If that fails, the
//! executor is marked dirty and the rollback is retried before the next
//! statement. Read-only transactions are refused: SQLite cannot enforce them.
//!
//! `begin` is deferred: the write lock is taken at the first write, and a
//! transaction that has read by then fails with `SQLITE_BUSY` if another
//! connection holds it, without waiting for the busy timeout. Begin a
//! transaction that reads before it writes with [`TxOptions::write`]
//! (`BEGIN IMMEDIATE`): it takes the lock at once, waiting within the busy
//! timeout.
//!
//! # Sharing
//!
//! A `rusqlite::Connection` cannot be used from two threads at once, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`SqlitePool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`SqliteExecutor`] and [`SqliteTx`] are `sync::Portal`s, read through a
//! [`SqliteCursor`]. It holds the connection's lock while it lives, and the
//! executor's other statements fail with `TxError::Busy` on any thread,
//! without waiting.
//!
//! SQLite runs in process, so a stream steps the prepared statement one row
//! at a time as the caller iterates; batches are grouped on the client, and
//! no more than one row is read ahead of the caller. Dropped early, the
//! statement is reset, which ends its read at once.
//!
//! Outside a transaction, an open stream is a read transaction of its own
//! until it ends or is dropped: in rollback-journal mode, writers on other
//! connections wait for it (within their busy timeout); in WAL mode they
//! don't.
//!
//! A model with `#[loaded]` fields steps its base statement beside the
//! statements loading its fields, one batch at a time, without reading
//! ahead.
//!
//! [`Transactional`]: rupa_core::sync::Transactional
//! [`TxConnection`]: rupa_core::sync::TxConnection
//! [`TxOptions::write`]: rupa_core::tx::TxOptions::write

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
mod error;
mod executor;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "pool")]
pub mod pool;
mod portal;
mod statement;
mod value;

#[cfg(feature = "dynamic")]
pub use driver::SqliteDriver;
pub use error::{ForeignKeysUnchanged, SqliteError};
pub use executor::{STATEMENT_CACHE_CAPACITY, SqliteExecutor, SqliteTx};
#[cfg(feature = "pool")]
pub use pool::{
    JournalMode, OpenMode, SqliteConn, SqliteManager, SqlitePool, SqlitePoolTx, SqliteTarget,
};
pub use portal::SqliteCursor;
