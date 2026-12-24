//! Streamed results on [`MySqlExecutor`]: its sync `Portal`, and the
//! cursor it reads with.

use std::iter::Peekable;
use std::mem;
use std::num::NonZeroUsize;
use std::sync::MutexGuard;
use std::vec;

use mysql::prelude::Queryable;
use mysql::{Binary, Conn, QueryResult};
use rupa_core::error::TxError;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::{Fetches, Report, now};
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::{Portal, begin_snapshot, within_snapshot};
use rupa_core::tx::Reading;
use rupa_core::{RowError, SqlType, Value};
use self_cell::{MutBorrow, self_cell};

use crate::statement::prepare_once;
use crate::value::{from_mysql, params};
use crate::{MySqlError, MySqlExecutor, MySqlTx};

/// A result read from the wire, borrowing its connection for `'a`. Opening
/// a stream reads its first row, or finds that there is none, ahead; asked
/// again after its end, the `mysql` crate would go on to the next result set
/// of a `CALL`.
type Results<'a> = Peekable<QueryResult<'a, 'a, 'a, Binary>>;

self_cell!(
    /// Rows read from the wire as the caller iterates: the `mysql` crate's
    /// result, which borrows the connection from the lock guard owned with
    /// it. Dropping it reads the rest of the result and discards it, then
    /// releases the lock.
    struct Lazy<'c> {
        owner: MutBorrow<Held<'c>>,

        #[not_covariant]
        dependent: Results,
    }
);

/// The connection's lock guard, and the statement prepared for one stream
/// when its SQL text was made at run time: it is closed on the server once
/// the stream's result is read or dropped, instead of being kept in the
/// connection's statement cache.
struct Held<'c> {
    conn: MutexGuard<'c, Conn>,
    once: Option<mysql::Statement>,
}

impl<'c> Held<'c> {
    fn new(conn: MutexGuard<'c, Conn>) -> Self {
        Self { conn, once: None }
    }

    /// Closes the statement prepared for one stream, if there is one.
    fn close(&mut self) -> Result<(), mysql::Error> {
        match self.once.take() {
            Some(statement) => self.conn.close(statement),
            None => Ok(()),
        }
    }
}

/// A stream dropped early closes its statement here, after its result is
/// read: `COM_STMT_CLOSE` has no reply, so a failed write is not reported
/// here but by the next statement on the broken connection.
impl Drop for Held<'_> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// A streamed result on a [`MySqlExecutor`], read from the wire as the
/// caller iterates; batches are grouped on the client. It holds the
/// connection's lock while it lives, and the executor's other statements
/// fail with `TxError::Busy` on any thread, without waiting. Statements
/// that passed their busy check before it opened finish first: it waits
/// for them before it takes the lock.
///
/// MySQL sends the whole result once the statement runs. Dropped early, the
/// cursor reads the rest from the wire and discards it before it releases
/// the connection, so nothing is owed, but the drop takes as long as
/// reading the rest.
///
/// It runs the statements loading `#[loaded]` fields beside its rows
/// ([`run_beside`](RowCursor::run_beside)) on the same connection, once it
/// has read the rest of its result, which it then serves from memory:
/// MySQL answers one statement at a time, and has no cursor a statement
/// could run between the batches of. Opened for them outside a
/// transaction ([`snapshot_cursor`](Portal::snapshot_cursor)), it owns a
/// `REPEATABLE READ READ ONLY` transaction with a consistent snapshot,
/// rolled back once it is dropped.
pub struct MySqlCursor<'c> {
    exec: &'c MySqlExecutor,
    rows: Rows<'c>,
    fetches: Fetches,
    current: Option<Lent>,
    _reading: Reading<'c>,
    snapshot: Option<MySqlTx<'c>>,
}

/// How a [`MySqlCursor`] reads its rows.
enum Rows<'c> {
    Lazy(Lazy<'c>),
    Buffered(Buffered<'c>),
    /// Between `Lazy` and `Buffered`; never read.
    Spent,
}

/// The rest of a result, read in full so that another statement could run
/// on the connection.
struct Buffered<'c> {
    conn: Held<'c>,
    rows: vec::IntoIter<mysql::Row>,
}

/// The row a [`MySqlCursor`] lends, as the `mysql` crate read it.
struct Lent(mysql::Row);

impl rupa_core::Row for Lent {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        let value = self.0.as_ref(index).ok_or(RowError::IndexOutOfRange {
            index,
            len: self.0.len(),
        })?;

        from_mysql(value, ty, index)
    }
}

impl RowCursor for MySqlCursor<'_> {
    type Error = MySqlError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, MySqlError>> {
        let next = match &mut self.rows {
            Rows::Lazy(lazy) => lazy.with_dependent_mut(|_, rows| rows.next())?,
            Rows::Buffered(buffered) => Ok(buffered.rows.next()?),
            Rows::Spent => return None,
        };

        match next {
            Ok(row) => Some(Ok(self.current.insert(Lent(row)))),
            Err(error) => {
                let error = MySqlError::from(error);

                within_snapshot(self.snapshot.as_ref(), || self.fetches.failed(&error));

                Some(Err(error))
            }
        }
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, MySqlError>> {
        let exec = self.exec;

        Some(within_snapshot(self.snapshot.as_ref(), || {
            self.rows
                .conn()
                .inspect_err(|e| self.fetches.failed(e))
                .and_then(|conn| exec.run_on(conn, statement, expect, Report::Observed))
        }))
    }
}

impl Rows<'_> {
    /// The connection, free for another statement once the rest of the
    /// result is read. A failed read leaves no rows.
    fn conn(&mut self) -> Result<&mut Conn, MySqlError> {
        *self = match mem::replace(self, Rows::Spent) {
            Rows::Lazy(mut lazy) => {
                let read = lazy.with_dependent_mut(|_, rows| rows.collect::<Result<Vec<_>, _>>());
                let mut conn = lazy.into_owner().into_inner();
                let closed = conn.close();
                let rows = read?;

                closed?;

                Rows::Buffered(Buffered {
                    conn,
                    rows: rows.into_iter(),
                })
            }
            rows => rows,
        };

        match self {
            Rows::Buffered(buffered) => Ok(&mut buffered.conn.conn),
            Rows::Lazy(_) | Rows::Spent => Err(TxError::Busy.into()),
        }
    }
}

/// Every result is read lazily; the batch size is not needed. See
/// [`MySqlCursor`]. MySQL describes a result's columns before it runs the
/// query, so opening reads the first row: the time and error of what the
/// server did for it are the statement's.
impl Portal for MySqlExecutor {
    type Cursor<'c> = MySqlCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<MySqlCursor<'c>, MySqlError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        let reading = self.gate.read()?;

        self.gate.wait_idle();

        let mut conn = self.raw_lock();

        self.clean_on(&mut conn)?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let params = params(&rendered.params)?;
        let info = self.info(&statement, &rendered);
        let rows = now(info, self.slow, || {
            Ok::<_, MySqlError>(Lazy::try_new(MutBorrow::new(Held::new(conn)), |held| {
                let Held { conn, once } = held.borrow_mut();

                let result = if rendered.keep.is_cached() {
                    conn.exec_iter(&*rendered.sql, params)?
                } else {
                    let prepared = once.insert(prepare_once(conn, &rendered.sql)?);

                    conn.exec_iter(&*prepared, params)?
                };
                let mut rows = result.peekable();

                match rows.next_if(Result::is_err) {
                    Some(Err(error)) => Err(error),
                    _ => Ok(rows),
                }
            })?)
        })?;

        Ok(MySqlCursor {
            exec: self,
            rows: Rows::Lazy(rows),
            fetches: Fetches::of(info, &rendered.sql),
            current: None,
            _reading: reading,
            snapshot: None,
        })
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<MySqlCursor<'c>, MySqlError> {
        let snapshot = begin_snapshot(self)?;
        let cursor = within_snapshot(snapshot.as_ref(), || self.cursor(statement, expect, batch))?;

        Ok(MySqlCursor { snapshot, ..cursor })
    }
}
