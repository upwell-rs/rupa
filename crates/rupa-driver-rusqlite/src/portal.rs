//! Streamed results on [`SqliteExecutor`]: its sync `Portal`, and the
//! cursor it reads with.

use std::num::NonZeroUsize;
use std::sync::MutexGuard;

use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::Portal;
use rupa_core::tx::Reading;
use rupa_core::{RowError, SqlType, Value};
use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator;
use rusqlite::{CachedStatement, Connection, Rows};
use self_cell::{MutBorrow, self_cell};

use crate::value::{Param, from_sql};
use crate::{SqliteError, SqliteExecutor};

self_cell!(
    /// A prepared statement from the connection's cache, which borrows the
    /// connection from the lock guard owned with it.
    struct Prepared<'c> {
        owner: MutexGuard<'c, Connection>,

        #[covariant]
        dependent: CachedStatement,
    }
);

self_cell!(
    /// The rows of a running statement, which borrow the statement mutably
    /// from the [`Prepared`] owned with them. Dropping them resets the
    /// statement, then returns it to the cache, then releases the lock.
    struct Stepping<'c> {
        owner: MutBorrow<Prepared<'c>>,

        #[covariant]
        dependent: Rows,
    }
);

/// A streamed result on a [`SqliteExecutor`], stepped as the caller
/// iterates: SQLite runs in process, so each row is computed when it is
/// asked for, and batches are grouped on the client. It holds the
/// connection's lock while it lives, and the executor's other statements
/// fail with `TxError::Busy` on any thread, without waiting. Statements
/// that passed their busy check before it opened finish first: it waits
/// for them before it takes the lock.
///
/// Dropped early, it resets the statement, which ends its read at once;
/// nothing is owed.
///
/// The row it lends is SQLite's current row itself: a column is decoded
/// straight from SQLite's buffer when it is read, without an intermediate
/// copy.
pub struct SqliteCursor<'c> {
    rows: Stepping<'c>,
    _reading: Reading<'c>,
}

impl RowCursor for SqliteCursor<'_> {
    type Error = SqliteError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, SqliteError>> {
        if let Err(e) = self.rows.with_dependent_mut(|_, rows| rows.advance()) {
            return Some(Err(e.into()));
        }

        self.rows.borrow_dependent().get()?;

        Some(Ok(&self.rows))
    }
}

/// The current row; only lent while there is one.
impl rupa_core::Row for Stepping<'_> {
    fn len(&self) -> usize {
        self.borrow_dependent()
            .get()
            .map_or(0, |row| row.as_ref().column_count())
    }

    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        let out_of_range = || RowError::IndexOutOfRange {
            index,
            len: self.len(),
        };
        let row = self.borrow_dependent().get().ok_or_else(out_of_range)?;
        let value = row.get_ref(index).map_err(|_| out_of_range())?;

        from_sql(value, ty, index)
    }
}

/// Every result steps lazily; the batch size is not needed. See
/// [`SqliteCursor`].
impl Portal for SqliteExecutor {
    type Cursor<'c> = SqliteCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<SqliteCursor<'c>, SqliteError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        let reading = self.gate.read()?;

        self.gate.wait_idle();

        let conn = self.raw_lock();

        self.clean_on(&conn)?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let prepared = Prepared::try_new(conn, |conn| conn.prepare_cached(&rendered.sql))?;
        let rows = Stepping::try_new(MutBorrow::new(prepared), |prepared| {
            let params = rusqlite::params_from_iter(rendered.params.iter().map(Param));

            prepared
                .borrow_mut()
                .with_dependent_mut(|_, statement| statement.query(params))
        })?;

        Ok(SqliteCursor {
            rows,
            _reading: reading,
        })
    }
}
