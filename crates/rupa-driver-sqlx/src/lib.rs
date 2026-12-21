//! Async RUPA executors on [`sqlx`]: Postgres, MySQL and SQLite.
//!
//! One generic executor, pool and registry driver, instantiated per
//! database by cargo feature:
//!
//! | feature | database | module | registry name | URL schemes |
//! |---|---|---|---|---|
//! | `postgres` | [`sqlx::Postgres`] | [`postgres`] | `sqlx-postgres` | `postgres`, `postgresql` |
//! | `mysql` | [`sqlx::MySql`] | [`mysql`] | `sqlx-mysql` | `mysql` |
//! | `sqlite` | [`sqlx::Sqlite`] | [`sqlite`] | `sqlx-sqlite` | `sqlite` |
//!
//! - [`SqlxExecutor`] wraps one sqlx connection (`PgConnection`,
//!   `MySqlConnection`, `SqliteConnection`).
//! - With the `pool` feature, [`SqlxPool`] pools them (on `deadpool`, like
//!   the tokio-postgres driver; see [`pool`] for why not sqlx's own pool).
//! - With the `dynamic` feature, `SqlxDriver` registers them (see
//!   `rupa_core::registry`).
//! - `tls-rustls` enables TLS on rustls, configured in the URL
//!   (`?sslmode=require`, `?ssl-mode=REQUIRED`).
//!
//! Every backend passes the shared conformance suite: results mean what they
//! mean on Postgres (MySQL `UPDATE`s report matched rows; sqlx sets
//! `CLIENT_FOUND_ROWS`), and values are stored exactly as the other rupa
//! drivers store them, so a database written by `rupa-driver-rusqlite` or
//! `rupa-driver-mysql` reads the same here.
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - prepared statements, by SQL text, per connection: sqlx's own LRU,
//!   sized by `statement_cache_size` in the database's options (sqlx's
//!   default: 100). The SQL is handed to sqlx as the render cache's
//!   `Arc<str>`, without copying.
//!
//! # Transactions
//!
//! [`SqlxExecutor`] is an asynchronous [`TxConnection`] and [`Transactional`]:
//! `begin` returns a [`SqlxTx`], and `begin` on that opens a savepoint. Transaction
//! control is rendered by rupa (isolation levels, read-only, savepoints) and
//! sent as plain SQL; sqlx's own `Transaction` type is not involved. A
//! `SqlxTx` dropped while open marks the executor dirty, and the rollback is
//! sent before the connection's next statement; [`SqlxPool`] closes a
//! connection returned with its transaction still open (see [`pool`]).
//!
//! On SQLite, `begin` is deferred: a transaction that reads before it writes
//! can fail its first write with `SQLITE_BUSY`, without waiting, when another
//! connection writes at the same time. Begin it with
//! [`TxOptions::write`](rupa_core::tx::TxOptions::write) (`BEGIN IMMEDIATE`)
//! to take the write lock at once, waiting within the busy timeout.
//!
//! Advisory locks (`rupa_core::lock`) work on PostgreSQL and MySQL as in
//! their native drivers: the MySQL executor releases a transaction-scoped
//! named lock when its transaction ends. SQLite refuses them with
//! `TxError::Unsupported`. A dropped session lock guard is released before
//! the next statement, after any owed rollback.
//!
//! # Streaming
//!
//! [`SqlxExecutor`] is an asynchronous `Portal`: a streamed query's
//! `execute` reads a result as
//! it is polled ([`SqlxCursor`]), holding the connection until the stream
//! is dropped, while the executor's other statements fail with
//! `TxError::Busy` without waiting; statements that passed their busy check
//! before the stream opened finish first. Batches of a `select` inside a transaction on
//! PostgreSQL come from a server-side cursor; everything else is read as
//! sqlx reads it and grouped into batches on the client.
//!
//! A model with `#[loaded]` fields streams through a server-side cursor on
//! PostgreSQL in its snapshot or a transaction. Everywhere else (MySQL,
//! SQLite, PostgreSQL with `snapshot(false)` outside a transaction) the rest
//! of the base result is read into memory before the first loads run. See
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".
//!
//! [`Transactional`]: rupa_core::asynchronous::Transactional
//! [`TxConnection`]: rupa_core::asynchronous::TxConnection

#![warn(missing_docs)]
// With no database feature there is nothing to instantiate the glue for.
#![cfg_attr(
    not(any(feature = "postgres", feature = "mysql", feature = "_sqlite")),
    allow(unused)
)]

mod backend;
#[doc(hidden)]
pub mod composites;
#[cfg(feature = "dynamic")]
mod driver;
mod error;
mod executor;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "mysql")]
pub mod mysql;
#[cfg(feature = "pool")]
pub mod pool;
mod portal;
#[cfg(feature = "postgres")]
pub mod postgres;
mod rows;
#[cfg(feature = "_sqlite")]
pub mod sqlite;

pub use backend::Backend;
#[cfg(feature = "dynamic")]
pub use driver::SqlxDriver;
pub use error::SqlxError;
pub use executor::{SqlxExecutor, SqlxTx};
#[cfg(feature = "pool")]
pub use pool::{PoolBackend, SqlxConn, SqlxManager, SqlxPool, SqlxPoolTx};
pub use portal::SqlxCursor;
/// Re-exported so applications use the same sqlx as this crate.
pub use sqlx;
