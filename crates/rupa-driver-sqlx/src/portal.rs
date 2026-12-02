//! Streamed results on [`SqlxExecutor`]: its async `Portal`, and the cursor
//! it reads with.

use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::vec;

use futures_util::lock::MutexGuard;
use futures_util::stream::{self, Stream};
use futures_util::{TryFutureExt, TryStreamExt};
use rupa_core::Dialect as _;
use rupa_core::asynchronous::{Executor as _, Portal};
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::AsyncRowCursor;
use rupa_core::tx::Reading;
use rupa_sql::cursor::server_batch;

use crate::rows::SqlxRow;
use crate::{Backend, SqlxError, SqlxExecutor, arguments};

type Rows<'c, DB> =
    Pin<Box<dyn Stream<Item = Result<<DB as sqlx::Database>::Row, SqlxError>> + Send + 'c>>;

/// A streamed result on a [`SqlxExecutor`], read as it is polled. It holds
/// the executor's connection from its first poll until it is dropped;
/// meanwhile the executor's other statements fail with `TxError::Busy`,
/// without waiting. On its first poll it waits for the statements that
/// passed their busy check before it was created, then takes the
/// connection.
///
/// - **Batches of a `select` inside a transaction on PostgreSQL** are
///   fetched through a server-side cursor (`DECLARE … NO SCROLL CURSOR`,
///   then `FETCH n` per batch), which is closed after the last one.
///   Dropped earlier, the cursor cannot await its `CLOSE`: the executor
///   owes it, reports itself dirty (`TxConnection::is_dirty`), and sends
///   it before its next statement (a rollback or commit, which closes the
///   cursor itself, makes it unnecessary).
/// - **Everything else** is read as sqlx reads it, and grouped into
///   batches on the client. PostgreSQL and MySQL read rows from the wire
///   as they arrive; dropped early, the rest of the result is still sent,
///   and sqlx discards it before the connection's next statement. SQLite
///   steps the statement on sqlx's worker thread, which reads up to the
///   connection's row channel size (sqlx's default: 50) ahead; dropped
///   early, the worker resets the statement. Either way nothing is owed.
///
/// The statement is sent on the first poll. Per stream, the cursor
/// allocates the future that opens it, and a lazily read result one cell
/// for the locked connection and sqlx's row stream (which sqlx boxes).
pub struct SqlxCursor<'c, DB: Backend> {
    rows: Rows<'c, DB>,
    current: Option<SqlxRow<DB>>,
    _reading: Reading<'c>,
}

impl<DB: Backend> AsyncRowCursor for SqlxCursor<'_, DB> {
    type Error = SqlxError;

    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn rupa_core::Row, SqlxError>>> {
        let next = ready!(self.rows.as_mut().poll_next(cx));

        Poll::Ready(next.map(|row| Ok(self.current.insert(SqlxRow(row?)) as &dyn rupa_core::Row)))
    }
}

/// Where a declared cursor's stream is: the locked connection, the rows of
/// the last `FETCH`, and whether a full batch says more may follow.
struct Batches<'c, DB: Backend> {
    exec: &'c SqlxExecutor<DB>,
    conn: MutexGuard<'c, DB::Connection>,
    fetch: Arc<str>,
    size: usize,
    rows: vec::IntoIter<DB::Row>,
    more: bool,
}

impl<DB: Backend> Batches<'_, DB> {
    /// The next row, fetching the next batch when the last one is read and
    /// closing the cursor after the last row.
    async fn step(mut self) -> Result<Option<(DB::Row, Self)>, SqlxError> {
        loop {
            if let Some(row) = self.rows.next() {
                return Ok(Some((row, self)));
            }

            if !self.more {
                self.exec.close_owed(&mut self.conn).await?;

                return Ok(None);
            }

            let rows = self.exec.fetch(&mut self.conn, &self.fetch).await?;

            self.more = rows.len() == self.size;
            self.rows = rows.into_iter();
        }
    }
}

impl<DB: Backend> SqlxExecutor<DB> {
    /// The connection for a stream, which entered the gate already, with
    /// what the connection owes sent. It waits for the statements that
    /// passed their busy check first, without holding the connection.
    async fn ready(&self) -> Result<MutexGuard<'_, DB::Connection>, SqlxError> {
        self.gate.idle().await;

        let mut conn = self.conn.lock().await;

        self.clean_on(&mut conn).await?;

        Ok(conn)
    }

    /// Rows read as sqlx reads them.
    async fn lazy(
        &self,
        statement: Statement,
    ) -> Result<impl Stream<Item = Result<DB::Row, SqlxError>> + Send + '_, SqlxError> {
        let conn = self.ready().await?;
        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let args = arguments::<DB>(&rendered.params)?;

        Ok(DB::lazy(conn, rendered.sql, args).map_err(|e| self.failed(e)))
    }

    /// Rows fetched `size` at a time through a server-side cursor, which
    /// the transaction the stream runs in keeps. `DECLARE` binds the
    /// query's parameters.
    async fn declared(
        &self,
        statement: Statement,
        size: NonZeroUsize,
    ) -> Result<impl Stream<Item = Result<DB::Row, SqlxError>> + Send + '_, SqlxError> {
        let mut conn = self.ready().await?;
        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let args = arguments::<DB>(&rendered.params)?;
        let id = self.cursor_ids.next();

        DB::fetch_once(&mut conn, Arc::from(id.declare(&rendered.sql)), args)
            .await
            .map_err(|e| self.failed(e))?;
        self.open_cursor.opened(id);

        let batches = Batches {
            exec: self,
            conn,
            fetch: Arc::from(id.fetch(size)),
            size: size.get(),
            rows: Vec::new().into_iter(),
            more: true,
        };

        Ok(stream::try_unfold(batches, Batches::step))
    }

    /// The next batch of a declared cursor. A failure aborted the
    /// transaction, whose rollback closes the cursor.
    async fn fetch(
        &self,
        conn: &mut DB::Connection,
        sql: &Arc<str>,
    ) -> Result<Vec<DB::Row>, SqlxError> {
        DB::fetch_once(conn, Arc::clone(sql), DB::Arguments::default())
            .await
            .map_err(|e| {
                self.open_cursor.forget();

                self.failed(e)
            })
    }
}

/// Batches of a `select` inside a transaction on PostgreSQL come from a
/// server-side cursor; everything else is read lazily. See [`SqlxCursor`].
impl<DB: Backend> Portal for SqlxExecutor<DB> {
    type Cursor<'c> = SqlxCursor<'c, DB>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<SqlxCursor<'c, DB>, SqlxError> {
        #[cfg(feature = "migrations")]
        crate::migrations::Engine::outside_run(&self.migration)?;

        let reading = self.gate.read()?;
        let server = server_batch(self.dialect().id(), &statement, batch, self.slot.is_open());
        let rows: Rows<'c, DB> = match server {
            None => Box::pin(self.lazy(statement).try_flatten_stream()),
            Some(size) => Box::pin(self.declared(statement, size).try_flatten_stream()),
        };

        Ok(SqlxCursor {
            rows,
            current: None,
            _reading: reading,
        })
    }
}
