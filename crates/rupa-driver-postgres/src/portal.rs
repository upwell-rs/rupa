//! Streamed results on [`PgExecutor`]: its sync `Portal`, and the cursor
//! it reads with.

use std::num::NonZeroUsize;
use std::sync::MutexGuard;
use std::vec;

use postgres::fallible_iterator::FallibleIterator;
use postgres::{Client, Row, RowIter};
use rupa_core::DialectId;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::Portal;
use rupa_core::tx::Reading;
use rupa_driver_tokio_postgres::cursor::lend;
use rupa_driver_tokio_postgres::shared::{Param, PgRow};
use rupa_sql::cursor::{CursorId, server_batch};
use self_cell::{MutBorrow, self_cell};

use crate::{PgError, PgExecutor};

self_cell!(
    /// Rows read from the wire as the caller iterates: `postgres`'s row
    /// iterator, which borrows the client from the lock guard owned with it.
    struct Lazy<'c> {
        owner: MutBorrow<MutexGuard<'c, Client>>,

        #[covariant]
        dependent: RowIter,
    }
);

/// A streamed result on a [`PgExecutor`], read as the caller iterates. It
/// holds the client's lock while it lives, and the executor's other
/// statements fail with `TxError::Busy` on any thread, without waiting.
/// Statements that passed their busy check before it opened finish first:
/// it waits for them before it takes the lock.
///
/// - **Batches inside a transaction** are fetched through a server-side
///   cursor (`DECLARE … NO SCROLL CURSOR`, then `FETCH n` per batch), which
///   is closed after the last one, or when the cursor is dropped earlier.
/// - **Everything else** is read from the wire as it arrives and grouped
///   into batches on the client. Dropped early, the rest of the result is
///   still sent by the server; the client discards it before the next
///   statement's answer, so nothing is owed.
pub struct PgCursor<'c> {
    rows: Rows<'c>,
    current: Option<PgRow>,
    _reading: Reading<'c>,
}

/// How a [`PgCursor`] reads its rows.
enum Rows<'c> {
    Lazy(Lazy<'c>),
    Declared(Declared<'c>),
}

/// The rows of a server-side cursor, a batch at a time.
struct Declared<'c> {
    client: MutexGuard<'c, Client>,
    id: CursorId,
    fetch: String,
    size: usize,
    rows: vec::IntoIter<Row>,
    more: bool,
    open: bool,
}

impl Declared<'_> {
    /// The next row, fetching the next batch when the last one is read and
    /// closing the cursor after the last row. A failed `FETCH` aborted the
    /// transaction, whose rollback closes the cursor.
    fn next(&mut self) -> Option<Result<Row, postgres::Error>> {
        loop {
            if let Some(row) = self.rows.next() {
                return Some(Ok(row));
            }

            if !self.open {
                return None;
            }

            if !self.more {
                self.open = false;

                return self.client.batch_execute(&self.id.close()).err().map(Err);
            }

            match self.client.query_typed(&self.fetch, &[]) {
                Ok(rows) => {
                    self.more = rows.len() == self.size;
                    self.rows = rows.into_iter();
                }
                Err(e) => {
                    self.open = false;

                    return Some(Err(e));
                }
            }
        }
    }
}

/// Closes a cursor dropped before its last row. A failed `CLOSE` is
/// ignored: the connection broke, or the transaction aborted and its
/// rollback closes the cursor.
impl Drop for Declared<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.client.batch_execute(&self.id.close());
        }
    }
}

impl RowCursor for PgCursor<'_> {
    type Error = PgError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, PgError>> {
        let next = match &mut self.rows {
            Rows::Lazy(lazy) => lazy.with_dependent_mut(|_, rows| rows.next().transpose()),
            Rows::Declared(declared) => declared.next(),
        };

        lend(&mut self.current, next)
    }
}

impl PgExecutor {
    /// Rows read from the wire as they arrive, on the locked `client`.
    fn lazy<'c>(
        &self,
        client: MutexGuard<'c, Client>,
        prepared: &postgres::Statement,
        params: &[rupa_core::Value],
    ) -> Result<Lazy<'c>, postgres::Error> {
        Lazy::try_new(MutBorrow::new(client), |client| {
            client
                .borrow_mut()
                .query_raw(prepared, params.iter().map(Param))
        })
    }

    /// Rows fetched `size` at a time through a server-side cursor on the
    /// locked `client`, which the transaction the stream runs in keeps.
    /// `DECLARE` binds the parameters with the types `prepared` (the query
    /// itself) takes, in one round trip.
    fn declare<'c>(
        &self,
        mut client: MutexGuard<'c, Client>,
        prepared: &postgres::Statement,
        sql: &str,
        params: &[rupa_core::Value],
        size: NonZeroUsize,
    ) -> Result<Declared<'c>, postgres::Error> {
        let id = self.cursor_ids.next();
        let typed = params
            .iter()
            .map(Param)
            .zip(prepared.params().iter().cloned());

        client.query_typed_raw(&id.declare(sql), typed)?.count()?;

        Ok(Declared {
            client,
            id,
            fetch: id.fetch(size),
            size: size.get(),
            rows: Vec::new().into_iter(),
            more: true,
            open: true,
        })
    }
}

/// Batches inside a transaction come from a server-side cursor; everything
/// else is read lazily. See [`PgCursor`].
impl Portal for PgExecutor {
    type Cursor<'c> = PgCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<PgCursor<'c>, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        let reading = self.gate.read()?;

        self.gate.wait_idle();

        let mut client = self.raw_lock();

        self.clean_on(&mut client)?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let prepared = self.prepare(&mut client, &rendered.sql)?;
        let params = &rendered.params;
        let rows = match server_batch(DialectId::Postgres, &statement, batch, self.slot.is_open()) {
            None => self.lazy(client, &prepared, params).map(Rows::Lazy),
            Some(size) => self
                .declare(client, &prepared, &rendered.sql, params, size)
                .map(Rows::Declared),
        };

        match rows {
            Ok(rows) => Ok(PgCursor {
                rows,
                current: None,
                _reading: reading,
            }),
            Err(e) => {
                self.statements.evict(&rendered.sql);

                Err(e.into())
            }
        }
    }
}
