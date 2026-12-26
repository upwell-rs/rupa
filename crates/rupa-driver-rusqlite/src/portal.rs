//! Streamed results on [`SqliteExecutor`]: its sync `Portal`, and the
//! cursor it reads with.

use std::mem;
use std::num::NonZeroUsize;
use std::sync::MutexGuard;

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::{Fetches, now};
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::{Portal, begin_snapshot, within_snapshot};
use rupa_core::tx::Reading;
use rupa_core::{RowError, SqlType, Value};
use rusqlite::fallible_streaming_iterator::FallibleStreamingIterator;
use rusqlite::{Connection, Rows};
use self_cell::{MutBorrow, self_cell};

use crate::executor::info;
use crate::statement::{Source, prepare, run_rendered};
use crate::value::{Param, from_sql};
use crate::{SqliteError, SqliteExecutor, SqliteTx};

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

/// A streamed result on a [`SqliteExecutor`], stepped as the caller
/// iterates: SQLite runs in process, so opening the cursor computes the
/// first row, and each later one is computed when it is asked for. Batches
/// are grouped on the client. It holds the connection's lock while it
/// lives, and the executor's other statements fail with `TxError::Busy` on
/// any thread, without waiting. Statements that passed their busy check
/// before it opened finish first: it waits for them before it takes the
/// lock.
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
    fetches: Fetches,
    /// Whether the statement stands on its first row, not lent yet.
    unread: bool,
    _reading: Reading<'c>,
    snapshot: Option<SqliteTx<'c>>,
}

impl RowCursor for SqliteCursor<'_> {
    type Error = SqliteError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, SqliteError>> {
        if !mem::take(&mut self.unread) {
            let advanced = self.held.with_dependent_mut(|_, running| {
                running.rows.with_dependent_mut(|_, rows| rows.advance())
            });

            if let Err(e) = advanced {
                let error = SqliteError::from(e);

                within_snapshot(self.snapshot.as_ref(), || self.fetches.failed(&error));

                return Some(Err(error));
            }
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
                    let info = info(statement, rendered.reported());

                    within_snapshot(self.snapshot.as_ref(), || {
                        now(info, self.exec.slow, || {
                            run_rendered(running.conn, &rendered, expect)
                        })
                    })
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
/// [`SqliteCursor`]. Binding the parameters runs nothing, so opening steps
/// to the first row: the time and error of a sort or an aggregate are the
/// statement's.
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
        let info = info(&statement, rendered.reported());
        let held = now(info, self.slow, || {
            let held = Held::try_new(conn, |conn| {
                let prepared = prepare(conn, &rendered.sql, rendered.keep)?;
                let rows = Stepping::try_new(MutBorrow::new(prepared), |prepared| {
                    let params = rusqlite::params_from_iter(rendered.params.iter().map(Param));

                    let mut rows = prepared.borrow_mut().query(params)?;

                    rows.advance()?;

                    Ok::<_, rusqlite::Error>(rows)
                })?;

                Ok::<_, rusqlite::Error>(Running { conn, rows })
            })?;

            Ok::<_, SqliteError>(held)
        })?;

        Ok(SqliteCursor {
            exec: self,
            held,
            fetches: Fetches::of(info, &rendered.sql),
            unread: true,
            _reading: reading,
            snapshot: None,
        })
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<SqliteCursor<'c>, SqliteError> {
        let snapshot = begin_snapshot(self)?;
        let cursor = within_snapshot(snapshot.as_ref(), || self.cursor(statement, expect, batch))?;

        Ok(SqliteCursor { snapshot, ..cursor })
    }
}
