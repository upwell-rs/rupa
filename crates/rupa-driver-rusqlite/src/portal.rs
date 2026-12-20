//! Streamed results on [`SqliteExecutor`]: its sync `Portal`, and the
//! cursor it reads with.

use std::num::NonZeroUsize;
use std::sync::MutexGuard;

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::{Portal, begin_snapshot};
use rupa_core::tx::Reading;
use rupa_core::{RowError, SqlType, Value};
use rupa_sql::Keep;
use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator;
use rusqlite::{CachedStatement, Connection, Rows, Statement as Prepared};
use self_cell::{MutBorrow, self_cell};

use crate::value::{Param, from_sql};
use crate::{SqliteError, SqliteExecutor, SqliteTx, run};

self_cell!(
    /// The connection's lock guard, and the running statement that borrows
    /// the connection from it. Dropping it resets the statement, then
    /// returns it to the cache, then releases the lock.
    struct Held<'c> {
        owner: MutexGuard<'c, Connection>,

        #[not_covariant]
        dependent: Running,
    }
);

/// A running statement, and the connection it runs on: SQLite steps
/// another statement on the same connection while it is open, which is
/// how the statements loading `#[loaded]` fields run beside its rows.
struct Running<'conn> {
    conn: &'conn Connection,
    rows: Stepping<'conn>,
}

self_cell!(
    /// The rows of a running statement, which borrow the statement from the
    /// connection's cache mutably.
    struct Stepping<'conn> {
        owner: MutBorrow<Source<'conn>>,

        #[covariant]
        dependent: Rows,
    }
);

/// A prepared statement: kept in the connection's cache, or, when its text was
/// made at run time, prepared for one call or stream alone.
pub(crate) enum Source<'conn> {
    Kept(CachedStatement<'conn>),
    Once(Prepared<'conn>),
}

impl<'conn> std::ops::Deref for Source<'conn> {
    type Target = Prepared<'conn>;

    fn deref(&self) -> &Prepared<'conn> {
        match self {
            Source::Kept(kept) => kept,
            Source::Once(once) => once,
        }
    }
}

impl std::ops::DerefMut for Source<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Source::Kept(kept) => kept,
            Source::Once(once) => once,
        }
    }
}

/// Prepares `sql`: through the connection's statement cache, or, unless `keep`
/// is [`Keep::Cached`], for one call or stream alone, finalized when dropped.
pub(crate) fn prepare<'conn>(
    conn: &'conn Connection,
    sql: &str,
    keep: Keep,
) -> rusqlite::Result<Source<'conn>> {
    Ok(if keep.is_cached() {
        Source::Kept(conn.prepare_cached(sql)?)
    } else {
        Source::Once(conn.prepare(sql)?)
    })
}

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
///
/// It runs the statements loading `#[loaded]` fields beside its rows on
/// the same connection, stepping both at once
/// ([`run_beside`](RowCursor::run_beside)). Opened for them outside a
/// transaction ([`snapshot_cursor`](Portal::snapshot_cursor)), it owns a
/// deferred `BEGIN`, rolled back once it is dropped: a read-only snapshot
/// its statements share.
pub struct SqliteCursor<'c> {
    exec: &'c SqliteExecutor,
    held: Held<'c>,
    _reading: Reading<'c>,
    _snapshot: Option<SqliteTx<'c>>,
}

impl RowCursor for SqliteCursor<'_> {
    type Error = SqliteError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, SqliteError>> {
        let advanced = self.held.with_dependent_mut(|_, running| {
            running.rows.with_dependent_mut(|_, rows| rows.advance())
        });

        if let Err(e) = advanced {
            return Some(Err(e.into()));
        }

        self.held
            .with_dependent(|_, running| running.rows.borrow_dependent().get().is_some())
            .then_some(Ok(&self.held as &dyn rupa_core::Row))
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, SqliteError>> {
        let ran = rupa_sql::render_cached(statement, &self.exec.dialect)
            .map_err(SqliteError::from)
            .and_then(|rendered| {
                self.held.with_dependent(|_, running| {
                    run(
                        running.conn,
                        &rendered.sql,
                        rendered.keep,
                        rendered.params.iter().map(Param),
                        expect,
                    )
                })
            });

        Some(ran)
    }
}

/// The current row; only lent while there is one.
impl rupa_core::Row for Held<'_> {
    fn len(&self) -> usize {
        self.with_dependent(|_, running| {
            running
                .rows
                .borrow_dependent()
                .get()
                .map_or(0, |row| row.as_ref().column_count())
        })
    }

    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        let out_of_range = || RowError::IndexOutOfRange {
            index,
            len: self.len(),
        };

        self.with_dependent(|_, running| {
            let row = running
                .rows
                .borrow_dependent()
                .get()
                .ok_or_else(out_of_range)?;
            let value = row.get_ref(index).map_err(|_| out_of_range())?;

            from_sql(value, ty, index)
        })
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
        let held = Held::try_new(conn, |conn| {
            let prepared = prepare(conn, &rendered.sql, rendered.keep)?;
            let rows = Stepping::try_new(MutBorrow::new(prepared), |prepared| {
                let params = rusqlite::params_from_iter(rendered.params.iter().map(Param));

                prepared.borrow_mut().query(params)
            })?;

            Ok::<_, rusqlite::Error>(Running { conn, rows })
        })?;

        Ok(SqliteCursor {
            exec: self,
            held,
            _reading: reading,
            _snapshot: None,
        })
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<SqliteCursor<'c>, SqliteError> {
        let snapshot = begin_snapshot(self)?;
        let cursor = self.cursor(statement, expect, batch)?;

        Ok(SqliteCursor {
            _snapshot: snapshot,
            ..cursor
        })
    }
}
