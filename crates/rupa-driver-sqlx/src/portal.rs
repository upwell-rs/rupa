//! Streamed results on [`SqlxExecutor`]: its async `Portal`, and the cursor
//! it reads with.

use std::future::Future;
use std::mem;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::vec;

use futures_util::lock::MutexGuard;
use futures_util::stream::{self, Stream};
use futures_util::{StreamExt as _, TryFutureExt, TryStreamExt};
use rupa_core::Dialect as _;
use rupa_core::asynchronous::{Executor as _, Portal, Snapshot, within_snapshot};
use rupa_core::exec::Outcome;
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::observe::{SqlText, StatementInfo, awaited};
use rupa_core::query::Expect;
use rupa_core::row::AsyncRowCursor;
use rupa_core::tx::Reading;
use rupa_sql::CachedSql;
use rupa_sql::cursor::server_batch;

use crate::composites::Connection;
use crate::executor::arguments;
use crate::rows::SqlxRow;
use crate::{Backend, SqlxError, SqlxExecutor};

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
///
/// It runs the statements loading `#[loaded]` fields beside its rows
/// ([`poll_beside`](AsyncRowCursor::poll_beside)) on the same connection:
/// between two `FETCH`es of a server-side cursor, whose batches the
/// loads size (a declared cursor locks the connection for each `FETCH`;
/// the busy check keeps every other statement out meanwhile); after
/// reading the rest of any other result, which it then serves from
/// memory. Opened for them outside a transaction
/// ([`snapshot_cursor`](Portal::snapshot_cursor)), it owns a read-only
/// snapshot transaction, begun on its first poll and committed once its
/// last row is read ([`poll_end`](AsyncRowCursor::poll_end)); dropped
/// earlier, the executor owes its rollback.
pub struct SqlxCursor<'c, DB: Backend> {
    exec: &'c SqlxExecutor<DB>,
    rows: Rows<'c, DB>,
    lazy: bool,
    read: Vec<DB::Row>,
    buffered: Option<vec::IntoIter<DB::Row>>,
    current: Option<SqlxRow<DB>>,
    beside: Option<Answer<'c, Outcome>>,
    control: Option<Answer<'c, ()>>,
    snapshot: Option<Snapshot<'c, SqlxExecutor<DB>>>,
    _reading: Reading<'c>,
}

/// A statement a [`SqlxCursor`] sends beside its rows, in flight.
type Answer<'c, T> = Pin<Box<dyn Future<Output = Result<T, SqlxError>> + Send + 'c>>;

impl<DB: Backend> SqlxCursor<'_, DB> {
    /// Polls the snapshot's `BEGIN` (`begin`) or `COMMIT`, sending it
    /// first; ready at once without a snapshot, or when it is already
    /// open (`begin`) or not (`COMMIT`).
    fn poll_control(&mut self, cx: &mut Context<'_>, begin: bool) -> Poll<Result<(), SqlxError>> {
        let Some(snapshot) = &mut self.snapshot else {
            return Poll::Ready(Ok(()));
        };

        if self.control.is_none() {
            let statement = match begin {
                true if snapshot.is_claimed() => snapshot.begin(),
                false if snapshot.is_open() => snapshot.commit(),
                _ => return Poll::Ready(Ok(())),
            };

            self.control = Some(Box::pin(self.exec.snapshot_control(statement)));
        }

        let Some(control) = &mut self.control else {
            return Poll::Ready(Ok(()));
        };
        let polled = within_snapshot(Some(&*snapshot), || control.as_mut().poll(cx));
        let answer = ready!(polled);

        self.control = None;
        snapshot.answered(answer.is_ok());

        Poll::Ready(answer)
    }

    /// Reads the rest of a lazily read result, then drops sqlx's stream,
    /// which holds the connection, so that it is free for another
    /// statement.
    fn poll_read_rest(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), SqlxError>> {
        while self.lazy && self.buffered.is_none() {
            let next = within_snapshot(self.snapshot.as_ref(), || self.rows.as_mut().poll_next(cx));

            match ready!(next) {
                Some(Ok(row)) => self.read.push(row),
                Some(Err(e)) => return Poll::Ready(Err(e)),
                None => {
                    self.rows = Box::pin(stream::empty());
                    self.buffered = Some(mem::take(&mut self.read).into_iter());
                }
            }
        }

        Poll::Ready(Ok(()))
    }
}

impl<DB: Backend> AsyncRowCursor for SqlxCursor<'_, DB> {
    type Error = SqlxError;

    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn rupa_core::Row, SqlxError>>> {
        if let Err(e) = ready!(self.poll_control(cx, true)) {
            return Poll::Ready(Some(Err(e)));
        }

        let next = match &mut self.buffered {
            Some(rows) => rows.next().map(Ok),
            None => ready!(within_snapshot(self.snapshot.as_ref(), || {
                self.rows.as_mut().poll_next(cx)
            })),
        };

        Poll::Ready(next.map(|row| Ok(self.current.insert(SqlxRow(row?)) as &dyn rupa_core::Row)))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, SqlxError>>> {
        if self.beside.is_none() {
            let rendered = ready!(self.poll_read_rest(cx))
                .and_then(|()| Ok(rupa_sql::render_cached(statement, &self.exec.dialect)?));

            match rendered {
                Ok(rendered) => {
                    let info = self.exec.info(statement, SqlText::Runtime);

                    self.beside = Some(Box::pin(self.exec.beside(info, rendered, expect)));
                }
                Err(e) => return Poll::Ready(Some(Err(e))),
            }
        }

        let Some(beside) = &mut self.beside else {
            return Poll::Ready(None);
        };
        let answer = ready!(within_snapshot(self.snapshot.as_ref(), || {
            beside.as_mut().poll(cx)
        }));

        self.beside = None;

        Poll::Ready(Some(answer))
    }

    /// The rows are read: sqlx's stream, which may still hold the
    /// connection, is dropped before the `COMMIT`.
    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), SqlxError>> {
        if self.control.is_none() {
            self.rows = Box::pin(stream::empty());
        }

        self.poll_control(cx, false)
    }
}

/// Where a declared cursor's stream is: the rows of the last `FETCH`, and
/// whether a full batch says more may follow. It locks the connection for
/// each `FETCH`, so that the statements loading `#[loaded]` fields run
/// between two.
struct Batches<'c, DB: Backend> {
    exec: &'c SqlxExecutor<DB>,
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

            let mut conn = self.exec.conn.lock().await;

            if !self.more {
                self.exec.close_owed(&mut conn).await?;

                return Ok(None);
            }

            let rows = self.exec.fetch(&mut conn, &self.fetch).await?;

            self.more = rows.len() == self.size;
            self.rows = rows.into_iter();
        }
    }
}

impl<DB: Backend> SqlxExecutor<DB> {
    /// The connection for a stream, which entered the gate already, with
    /// what the connection owes sent. It waits for the statements that
    /// passed their busy check first, without holding the connection.
    async fn ready(&self) -> Result<MutexGuard<'_, Connection<DB>>, SqlxError> {
        self.gate.idle().await;

        let mut conn = self.conn.lock().await;

        self.clean_on(&mut conn).await?;

        Ok(conn)
    }

    /// Runs `rendered` beside an open cursor, whose reading guard stands
    /// in for the busy check. `info` describes it but for its text, which
    /// only `rendered`, owned here, can lend.
    async fn beside(
        &self,
        mut info: StatementInfo<'static>,
        rendered: CachedSql,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let mut conn = self.conn.lock().await;

        info.sql = SqlText::from(rendered.reported());

        awaited(
            info,
            self.slow,
            self.run_rendered(&mut conn, &rendered, expect),
        )
        .await
    }

    /// Sends the `BEGIN` or `COMMIT` of the snapshot an open cursor owns,
    /// after what the connection owes; the cursor's reading guard stands
    /// in for the busy check.
    async fn snapshot_control(&self, statement: TxStatement) -> Result<(), SqlxError> {
        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;
        let mut conn = self.ready().await?;

        DB::script(&mut conn, &sql)
            .await
            .map_err(|e| self.failed(e))?;
        self.locks.after_control(&statement);

        Ok(())
    }

    /// Rows read as sqlx reads them. sqlx sends the statement when its
    /// stream is first polled, so opening reads the first row.
    async fn lazy(
        &self,
        statement: Statement,
    ) -> Result<impl Stream<Item = Result<DB::Row, SqlxError>> + Send + '_, SqlxError> {
        let mut conn = self.ready().await?;
        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let info = self.info(&statement, SqlText::from(rendered.reported()));
        let (first, rows) = awaited(info, self.slow, async {
            let args = arguments(&mut conn, &rendered.params)
                .await
                .map_err(|e| self.failed(e))?;
            let mut rows = DB::lazy(conn, Arc::clone(&rendered.sql), args, rendered.keep)
                .map_err(|e| self.failed(e))
                .fuse();
            let first = rows.try_next().await?;

            Ok::<_, SqlxError>((first, rows))
        })
        .await?;

        Ok(stream::iter(first.map(Ok)).chain(rows))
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
        let id = self.cursor_ids.next();
        let info = self.info(&statement, SqlText::from(rendered.reported()));

        awaited(info, self.slow, async {
            let args = arguments(&mut conn, &rendered.params)
                .await
                .map_err(|e| self.failed(e))?;

            DB::fetch_once(&mut conn, Arc::from(id.declare(&rendered.sql)), args)
                .await
                .map_err(|e| self.failed(e))
        })
        .await?;
        self.open_cursor.opened(id);

        drop(conn);

        let batches = Batches {
            exec: self,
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
            exec: self,
            rows,
            lazy: server.is_none(),
            read: Vec::new(),
            buffered: None,
            current: None,
            beside: None,
            control: None,
            snapshot: None,
            _reading: reading,
        })
    }

    /// The snapshot's slot is claimed before the cursor opens, so its
    /// batches come from a server-side cursor in the snapshot on
    /// PostgreSQL.
    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<SqlxCursor<'c, DB>, SqlxError> {
        let snapshot = Snapshot::claim(self)?;
        let cursor = self.cursor(statement, expect, batch)?;

        Ok(SqlxCursor { snapshot, ..cursor })
    }
}
