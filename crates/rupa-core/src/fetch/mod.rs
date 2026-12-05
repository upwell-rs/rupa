//! Streamed results: what a query reads one row or one batch at a time,
//! while borrowing its connection, instead of decoding everything first.
//!
//! A streamed query names only std and futures traits. Its result type says
//! what each item is:
//!
//! | query | items |
//! |---|---|
//! | `Query<impl Iterator<Item = T>>` / `Query<impl Stream<Item = T>>` | one row each, from [`streamed`](crate::query::Query::streamed) |
//! | `… Item = Vec<T> …` | batches of a size chosen at run time, from [`batches(n)`](crate::query::Query::batches) |
//! | `… Item = Batch<N, T> …` | batches of `N` rows, from [`batched`](crate::query::Query::batched) |
//!
//! Only the last batch is shorter. A streamed query runs with
//! `query.execute(&tx)`, like any other ([`Execute`](crate::exec::Execute)),
//! on a `Portal`: a transaction or a checked-out connection. The iterator
//! form runs on a sync one and the stream form on an async one; the
//! `Query<Rows<T>>` that the builders return runs on both.
//!
//! ```ignore
//! fn pinned() -> Query<impl Iterator<Item = Note>> {
//!     select::<Note>().filter(Note::PINNED.eq(true)).streamed()
//! }
//!
//! let tx = db.begin()?;
//! for note in pinned().execute(&tx) {
//!     let note = note?;
//! }
//! ```
//!
//! # The connection is busy while a result is open
//!
//! A streamed result borrows its connection until it is dropped or read to
//! the end. Meanwhile a statement on that connection that the driver can't
//! run beside the result, a second stream included, fails at once with
//! [`TxError::Busy`](crate::error::TxError::Busy): nothing waits for the
//! result, so nothing deadlocks. Today every driver refuses all of them. A
//! driver whose backend can interleave a statement with an open result (a
//! PostgreSQL cursor inside a transaction, SQLite) may run it in a later
//! release, so don't rely on `Busy` to tell that a result is open. A statement that had already started on
//! another thread or task finishes first: the result waits for it before it
//! sends anything. A connection shared between threads fails their statements
//! too, so stream on a transaction or a checked-out connection.
//!
//! A pool streams on a connection it checks out for the result, on its first
//! read, so its results are never busy: each has its own connection, and the
//! pool's other statements run on others. A stream holds its pool connection
//! until it's dropped.
//!
//! # Errors are items
//!
//! A failure to open the result, read a row or decode it is an `Err` item,
//! and the last one: the result ends after it, and a batch it interrupted is
//! not returned.
//!
//! # Where batches are made
//!
//! The batch size is a hint to the driver; the items are the same either
//! way.
//!
//! - **PostgreSQL inside a transaction**: a `select` read in batches is
//!   fetched through a server-side cursor (`DECLARE`, then `FETCH n` per
//!   batch), so one batch at a time crosses the wire.
//! - **PostgreSQL everywhere else** (outside a transaction, one-row items,
//!   writes with `RETURNING`): rows are read from the wire as they arrive
//!   and grouped on the client. Dropping such a result early still lets the
//!   server send the rest, which the driver discards.
//! - **MySQL**: the server sends the whole result, which is read from the
//!   wire a row at a time and grouped on the client (server-side cursors
//!   are not reachable from the drivers). A result dropped early is read to
//!   its end and discarded before the connection is used again.
//! - **SQLite** runs in process: the statement is stepped one row at a
//!   time as the caller reads (on `rupa-driver-sqlx`, by sqlx's worker
//!   thread, a bounded number of rows ahead), and batches are grouped on
//!   the client. A result dropped early resets the statement, which ends
//!   it.
//! - **The memory backend** evaluates the statement first and hands its
//!   rows out one at a time.

#[cfg(any(feature = "sync", feature = "async"))]
mod decode;
mod item;
#[cfg(any(feature = "sync", feature = "async"))]
mod load;
#[cfg(any(feature = "sync", feature = "async"))]
mod peek;
#[cfg(all(test, feature = "sync"))]
mod tests;

#[cfg(feature = "sync")]
pub use decode::Decode;
#[cfg(feature = "async")]
pub use decode::DecodeStream;
#[cfg(all(feature = "sync", feature = "async"))]
pub use decode::SyncStream;
#[cfg(feature = "async")]
pub use futures_util::stream::Stream;
pub use item::{Batch, Batching, Fetch, Rows};
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use load::Plan;
#[cfg(feature = "async")]
#[doc(hidden)]
pub use peek::Peek;
#[cfg(any(feature = "sync", feature = "async"))]
#[doc(hidden)]
pub use peek::Peeked;
