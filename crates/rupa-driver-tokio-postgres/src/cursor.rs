//! What both PostgreSQL drivers' streamed results share: when a stream
//! reads its batches through a server-side cursor, the SQL that declares,
//! fetches from and closes one, and how a read row is lent to the decoder.
//!
//! Batches inside the caller's transaction are fetched with
//! `DECLARE … NO SCROLL CURSOR` and `FETCH n`, so the server keeps the rest
//! of the result. Everywhere else, and for one-row items, rows are read from
//! the wire as the caller goes and grouped on the client. A stream never
//! opens a transaction of its own and never declares `WITH HOLD`, which
//! would materialize the whole result at commit.

use std::fmt::Display;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};

use rupa_core::RowError;
use rupa_core::ir::Statement;

use crate::shared::PgRow;

/// A server-side cursor a batched stream declared, named `"rupa_<n>"`:
/// unique per connection, so a cursor left open (its stream was cancelled
/// while declaring it) never collides with the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorId(u64);

impl CursorId {
    /// `DECLARE` for `query`, whose parameters are bound with it.
    pub fn declare(self, query: &str) -> String {
        format!("DECLARE \"rupa_{}\" NO SCROLL CURSOR FOR {query}", self.0)
    }

    /// `FETCH` of the next `rows` rows.
    pub fn fetch(self, rows: NonZeroUsize) -> String {
        format!("FETCH {rows} FROM \"rupa_{}\"", self.0)
    }

    /// `CLOSE`.
    pub fn close(self) -> String {
        format!("CLOSE \"rupa_{}\"", self.0)
    }

    /// The id as a number, for a connection to record which cursor it owes
    /// a `CLOSE`.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The id `n`, as [`get`](Self::get) returned it.
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// Hands out a connection's [`CursorId`]s.
#[derive(Debug, Default)]
pub struct CursorIds(AtomicU64);

impl CursorIds {
    /// The next unused id.
    pub fn next(&self) -> CursorId {
        CursorId(self.0.fetch_add(1, Ordering::Relaxed))
    }
}

/// The batch size to `FETCH` with when `statement` streams through a
/// server-side cursor, or `None` when its rows are read lazily.
///
/// Only batches of a `SELECT` inside a transaction declare one: `DECLARE`
/// needs a transaction (rupa opens none for a stream), accepts only a
/// query, and gains nothing for one-row items. Raw SQL and `RETURNING`
/// statements are read lazily.
pub fn server_batch(
    statement: &Statement,
    batch: Option<NonZeroUsize>,
    in_transaction: bool,
) -> Option<NonZeroUsize> {
    match statement {
        Statement::Select(_) if in_transaction => batch,
        _ => None,
    }
}

/// Lends the row `next` read to the decoder through `current`, which
/// keeps it until the next read; a failure becomes the stream's error item.
pub fn lend<E: Display>(
    current: &mut Option<PgRow>,
    next: Option<Result<tokio_postgres::Row, E>>,
) -> Option<Result<&dyn rupa_core::Row, RowError>> {
    match next? {
        Ok(row) => Some(Ok(current.insert(PgRow(row)))),
        Err(error) => Some(Err(RowError::Driver(error.to_string()))),
    }
}
