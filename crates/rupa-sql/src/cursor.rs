//! Server-side cursors for streamed batches: when a stream reads its
//! batches through one ([`server_batch`]), the SQL that declares, fetches
//! from and closes it ([`CursorId`]), and the bookkeeping of a cursor a
//! dropped stream left open ([`OpenCursor`]). Not public API: shared by
//! the PostgreSQL drivers (`rupa-driver-postgres`,
//! `rupa-driver-tokio-postgres` and `rupa-driver-sqlx`'s PostgreSQL).
//!
//! Only PostgreSQL batches on the server, and only inside the caller's
//! transaction: `DECLARE … NO SCROLL CURSOR`, then `FETCH n` per batch, so
//! the server keeps the rest of the result. Everywhere else, and for
//! one-row items, rows are read as the caller goes and grouped on the
//! client. A stream never opens a transaction of its own and never
//! declares `WITH HOLD`, which would materialize the whole result at
//! commit.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};

use rupa_core::DialectId;
use rupa_core::ir::Statement;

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

/// The server-side cursor open on a connection, if any: set once its
/// `DECLARE` was answered, taken before its `CLOSE` is sent. Once the
/// stream that declared it is gone, a cursor still recorded is a `CLOSE`
/// the connection owes.
#[derive(Debug)]
pub struct OpenCursor(AtomicU64);

impl OpenCursor {
    const NONE: u64 = u64::MAX;

    /// Records `id`, whose `DECLARE` was answered.
    pub fn opened(&self, id: CursorId) {
        self.0.store(id.0, Ordering::Relaxed);
    }

    /// The recorded cursor, no longer recorded: whoever takes it sends its
    /// `CLOSE`, so concurrent statements never close it twice.
    pub fn take(&self) -> Option<CursorId> {
        match self.0.swap(Self::NONE, Ordering::Relaxed) {
            Self::NONE => None,
            id => Some(CursorId(id)),
        }
    }

    /// Forgets the cursor: the transaction it lived in ended, or aborted,
    /// which closes it.
    pub fn forget(&self) {
        self.0.store(Self::NONE, Ordering::Relaxed);
    }

    /// Whether a cursor is recorded.
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Relaxed) != Self::NONE
    }
}

impl Default for OpenCursor {
    fn default() -> Self {
        Self(AtomicU64::new(Self::NONE))
    }
}

/// The batch size to `FETCH` with when `statement` streams through a
/// server-side cursor on `dialect`, or `None` when its rows are read
/// lazily.
///
/// Only batches of a `SELECT` inside a transaction on PostgreSQL declare
/// one: `DECLARE` needs a transaction (rupa opens none for a stream),
/// accepts only a query, and gains nothing for one-row items. Raw SQL and
/// `RETURNING` statements are read lazily. MySQL's server-side cursors are
/// not reachable from its drivers, and SQLite runs in process.
pub fn server_batch(
    dialect: DialectId,
    statement: &Statement,
    batch: Option<NonZeroUsize>,
    in_transaction: bool,
) -> Option<NonZeroUsize> {
    match (dialect, statement) {
        (DialectId::Postgres, Statement::Select(_)) if in_transaction => batch,
        _ => None,
    }
}
