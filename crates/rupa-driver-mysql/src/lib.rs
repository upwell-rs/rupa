//! Synchronous RUPA executor on the [`mysql`] crate (MySQL 8.0.19+).
//!
//! - [`MySqlExecutor`] wraps one `mysql::Conn`.
//! - With the `pool` feature, [`MySqlPool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `MySqlDriver` registers the driver for
//!   `mysql:` URLs (see `rupa_core::registry`).
//!
//! For async code, prefer the sqlx-based driver (`rupa-driver-sqlx`, feature
//! `mysql`): this one blocks the calling thread for each round trip.
//!
//! # Semantics
//!
//! RUPA reproduces Postgres semantics on every backend. For MySQL that needs
//! one connection setting: `UPDATE` must report *matched* rows, not changed
//! ones (`CLIENT_FOUND_ROWS`), so that `bool`/count results of an update mean
//! the same as on Postgres. [`MySqlExecutor::connect`] and the pool set it;
//! a connection passed to [`MySqlExecutor::new`] must have been opened with
//! it ([`found_rows`] adds it to your options).
//!
//! # Transactions
//!
//! [`MySqlExecutor`] is a [`TxConnection`] and [`Transactional`]: `begin`
//! returns a [`MySqlTx`]; nested `begin` opens a savepoint; a dropped
//! `MySqlTx` rolls back immediately (or, if that fails, before the next
//! statement). Transaction-control statements that render as several
//! statements (an isolation level plus `START TRANSACTION`) are sent one by
//! one, since the driver doesn't use the multi-statement protocol.
//!
//! # Advisory locks
//!
//! Advisory locks (`rupa_core::lock`) are MySQL named locks (`GET_LOCK`),
//! which belong to the session. The executor releases a transaction-scoped
//! one (`RELEASE_LOCK`) right after its transaction commits or rolls back,
//! or the savepoint it was taken in is rolled back, so it behaves like
//! PostgreSQL's `pg_advisory_xact_lock`.
//!
//! # Sharing
//!
//! A `mysql::Conn` runs one statement at a time through `&mut`, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`MySqlPool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`MySqlExecutor`] and [`MySqlTx`] are `sync::Portal`s, read through a
//! [`MySqlCursor`]. It holds the connection's lock while it lives, and the
//! executor's other statements fail with `TxError::Busy` on any thread,
//! without waiting; statements that passed their busy check before the
//! stream opened finish first.
//!
//! Rows are read from the wire as the caller iterates, and batches are
//! grouped on the client: MySQL's server-side cursors exist only for
//! prepared statements opened with `CURSOR_TYPE_READ_ONLY`, which the
//! `mysql` crate does not expose, so the server sends the whole result and
//! the client reads it a row at a time. A stream dropped before its last
//! row reads the rest of the result from the wire and discards it before
//! the lock is released (the protocol has no way to stop a result), so the
//! connection is clean, but the drop takes as long as reading the rest.
//!
//! A model with `#[loaded]` fields reads the rest of its base result into
//! memory before the first loads run, since MySQL answers one statement at
//! a time: memory grows with the whole base result. See
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".
//!
//! [`Transactional`]: rupa_core::sync::Transactional
//! [`TxConnection`]: rupa_core::sync::TxConnection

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
pub use driver::MySqlDriver;
pub use error::MySqlError;
pub use executor::{MySqlExecutor, MySqlTx, found_rows};
#[cfg(feature = "pool")]
pub use pool::{MySqlConn, MySqlManager, MySqlPool, MySqlPoolTx};
pub use portal::MySqlCursor;
