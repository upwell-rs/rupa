//! Streamed results on [`PgExecutor`]: its sync `Portal`, and the cursor
//! it reads with.

use std::mem;
use std::num::NonZeroUsize;
use std::sync::MutexGuard;
use std::vec;

use postgres::fallible_iterator::{FallibleIterator, Fuse, Peekable};
use postgres::{Client, Row, RowIter};
use rupa_core::DialectId;
use rupa_core::error::TxError;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::{Fetches, now};
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::{Portal, begin_snapshot, within_snapshot};
use rupa_core::tx::Reading;
use rupa_driver_tokio_postgres::cursor::lend;
use rupa_driver_tokio_postgres::shared::{Param, PgRow};
use rupa_sql::cursor::{CursorId, server_batch};
use self_cell::{MutBorrow, self_cell};

use crate::statement::info;
use crate::{PgError, PgExecutor, PgTx};

self_cell!(
    /// Rows read from the wire as the caller iterates: the rows not served
    /// yet, which borrow the client from the lock guard owned with them.
    struct Lazy<'c> {
        owner: MutBorrow<MutexGuard<'c, Client>>,

        #[not_covariant]
        dependent: Unread,
    }
);

/// `postgres`'s row iterator, whose first row is read when the cursor opens.
/// It is fused, since reading past its end is an error.
type Unread<'a> = Peekable<Fuse<RowIter<'a>>>;

/// A streamed result on a [`PgExecutor`], read as the caller iterates. It
/// holds the client's lock while it lives, and the executor's other
/// statements fail with `TxError::Busy` on any thread, without waiting.
/// Statements that passed their busy check before it opened finish first:
/// it waits for them before it takes the lock.
///
/// Opening it reads the first row or batch, so the cursor of a query that
/// fails that early does not open.
///
/// - **Batches inside a transaction** are fetched through a server-side
///   cursor (`DECLARE … NO SCROLL CURSOR`, then `FETCH n` per batch), which
///   is closed after the last one, or when the cursor is dropped earlier.
/// - **Everything else** is read from the wire as it arrives and grouped
///   into batches on the client. Dropped early, the rest of the result is
///   still sent by the server; the client discards it before the next
///   statement's answer, so nothing is owed.
///
/// It runs the statements loading `#[loaded]` fields beside its rows
/// ([`run_beside`](RowCursor::run_beside)) on the same client: between two
/// `FETCH`es of a server-side cursor; after reading the rest of a result
/// read from the wire, which it then serves from memory, since the
/// protocol answers one statement at a time. Opened for them outside a
/// transaction ([`snapshot_cursor`](Portal::snapshot_cursor)), it owns a
/// `REPEATABLE READ READ ONLY` transaction, which its batches are fetched
/// in, rolled back once it is dropped.
pub struct PgCursor<'c> {
    exec: &'c PgExecutor,
    rows: Rows<'c>,
    fetches: Fetches,
    current: Option<PgRow>,
    _reading: Reading<'c>,
    snapshot: Option<PgTx<'c>>,
}

/// How a [`PgCursor`] reads its rows.
enum Rows<'c> {
    Lazy(Lazy<'c>),
    Declared(Declared<'c>),
    Buffered(Buffered<'c>),
    /// Between `Lazy` and `Buffered`; never read.
    Spent,
}

/// The rest of a result read from the wire, read in full so that another
/// statement could run on the client.
struct Buffered<'c> {
    client: MutexGuard<'c, Client>,
    rows: vec::IntoIter<Row>,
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
    /// Fetches the next batch. A failed `FETCH` aborted the transaction,
    /// whose rollback closes the cursor.
    fn fetch(&mut self) -> Result<(), postgres::Error> {
        let fetched = self.client.query_typed(&self.fetch, &[]);

        self.open = fetched.is_ok();

        let rows = fetched?;

        self.more = rows.len() == self.size;
        self.rows = rows.into_iter();

        Ok(())
    }

    /// The next row, fetching the next batch when the last one is read and
    /// closing the cursor after the last row.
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

            if let Err(e) = self.fetch() {
                return Some(Err(e));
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
            Rows::Buffered(buffered) => buffered.rows.next().map(Ok),
            Rows::Spent => None,
        };
        let next = next.map(|row| row.map_err(PgError::from));

        if let Some(Err(e)) = &next {
            within_snapshot(self.snapshot.as_ref(), || self.fetches.failed(e));
        }

        lend(&mut self.current, next)
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, PgError>> {
        let exec = self.exec;

        Some(within_snapshot(self.snapshot.as_ref(), || {
            self.rows
                .client()
                .inspect_err(|e| self.fetches.failed(e))
                .and_then(|client| exec.beside(client, statement, expect))
        }))
    }
}

impl Rows<'_> {
    /// The client, free for another statement: a server-side cursor's
    /// between two `FETCH`es, a result read from the wire's once the rest
    /// of it is read. A failed read leaves no rows.
    fn client(&mut self) -> Result<&mut Client, PgError> {
        *self = match mem::replace(self, Rows::Spent) {
            Rows::Lazy(mut lazy) => {
                let read = lazy.with_dependent_mut(|_, rows| rows.collect::<Vec<_>>());
                let client = lazy.into_owner().into_inner();

                Rows::Buffered(Buffered {
                    client,
                    rows: read?.into_iter(),
                })
            }
            rows => rows,
        };

        match self {
            Rows::Declared(declared) => Ok(&mut declared.client),
            Rows::Buffered(buffered) => Ok(&mut buffered.client),
            Rows::Lazy(_) | Rows::Spent => Err(TxError::Busy.into()),
        }
    }
}

impl PgExecutor {
    /// Rows read from the wire as they arrive, on the locked `client`. The
    /// server answers with the first row, or the error the query failed with
    /// before it, only once it ran that far: the row is read here.
    fn lazy<'c>(
        &self,
        client: MutexGuard<'c, Client>,
        prepared: &postgres::Statement,
        params: &[rupa_core::Value],
    ) -> Result<Lazy<'c>, postgres::Error> {
        Lazy::try_new(MutBorrow::new(client), |client| {
            let mut rows = client
                .borrow_mut()
                .query_raw(prepared, params.iter().map(Param))?
                .fuse()
                .peekable();

            rows.peek()?;

            Ok(rows)
        })
    }

    /// Rows fetched `size` at a time through a server-side cursor on the
    /// locked `client`, which the transaction the stream runs in keeps.
    /// `DECLARE` binds the parameters with the types `prepared` (the query
    /// itself) takes, in one round trip. The query first runs in the first
    /// `FETCH`, which is sent here.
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

        let mut declared = Declared {
            client,
            id,
            fetch: id.fetch(size),
            size: size.get(),
            rows: Vec::new().into_iter(),
            more: true,
            open: true,
        };

        declared.fetch()?;

        Ok(declared)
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
        let params = &rendered.params;
        let size = server_batch(DialectId::Postgres, &statement, batch, self.slot.is_open());
        let info = info(&statement, rendered.reported());
        let rows = now(info, self.slow, || {
            let prepared = self.prepare(&mut client, &rendered.sql, rendered.keep)?;
            let rows = match size {
                None => self.lazy(client, &prepared, params).map(Rows::Lazy),
                Some(size) => self
                    .declare(client, &prepared, &rendered.sql, params, size)
                    .map(Rows::Declared),
            };

            Ok(rows?)
        });

        match rows {
            Ok(rows) => Ok(PgCursor {
                exec: self,
                rows,
                fetches: Fetches::of(info, &rendered.sql),
                current: None,
                _reading: reading,
                snapshot: None,
            }),
            Err(e) => {
                self.statements.evict(&rendered.sql);

                Err(e)
            }
        }
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<PgCursor<'c>, PgError> {
        let snapshot = begin_snapshot(self)?;
        let cursor = within_snapshot(snapshot.as_ref(), || self.cursor(statement, expect, batch))?;

        Ok(PgCursor { snapshot, ..cursor })
    }
}
