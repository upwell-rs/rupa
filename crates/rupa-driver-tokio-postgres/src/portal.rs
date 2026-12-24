//! Streamed results on [`PgExecutor`]: its async `Portal`, the cursor it
//! reads with, and the `CLOSE` a dropped one leaves owed.

use std::future::Future;
use std::mem;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::vec;

use futures_util::stream::{self, Stream};
use futures_util::{StreamExt, TryFutureExt, TryStreamExt};
use rupa_core::DialectId;
use rupa_core::asynchronous::{Portal, Snapshot, within_snapshot};
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::{Fetches, SqlText};
use rupa_core::query::Expect;
use rupa_core::row::AsyncRowCursor;
use rupa_core::tx::Reading;
use rupa_sql::cursor::server_batch;
use tokio_postgres::Row;

use crate::PgExecutor;
use crate::cursor::lend;
use crate::shared::{Param, PgError, PgRow};
use crate::statement::info;

type Rows<'c> = Pin<Box<dyn Stream<Item = Result<Row, PgError>> + Send + 'c>>;

/// A streamed result on a [`PgExecutor`], read as it is polled. While it
/// lives, the executor's other statements fail with `TxError::Busy`.
///
/// - **Batches inside a transaction** are fetched through a server-side
///   cursor (`DECLARE … NO SCROLL CURSOR`, then `FETCH n` per batch), which
///   is closed after the last one. Dropped earlier, the cursor cannot await
///   its `CLOSE`: the executor owes it, reports itself dirty
///   (`TxConnection::is_dirty`), and sends it before its next
///   statement (a rollback or commit, which closes the cursor itself, makes
///   it unnecessary).
/// - **Everything else** is read from the wire as it arrives and grouped
///   into batches on the client. Dropped early, the rest of the result is
///   still sent by the server; the client discards it before the
///   connection's next answer, so nothing is owed.
///
/// The statement is sent on the first poll, which is ready once the first
/// row or batch is read. The cursor allocates once for the future that opens
/// it, and a result read from the wire once more for its row stream.
///
/// It runs the statements loading `#[loaded]` fields beside its rows
/// ([`poll_beside`](AsyncRowCursor::poll_beside)) on the same client:
/// between two `FETCH`es of a server-side cursor, whose batches the
/// loads size; after reading the rest of a result read from the wire,
/// which it then serves from memory, since the server answers one
/// statement at a time. Opened for them outside a transaction
/// ([`snapshot_cursor`](Portal::snapshot_cursor)), it owns a
/// `REPEATABLE READ READ ONLY` transaction, begun on its first poll and
/// committed once its last row is read
/// ([`poll_end`](AsyncRowCursor::poll_end)); dropped earlier, the executor
/// owes its rollback.
pub struct PgCursor<'c> {
    exec: &'c PgExecutor,
    rows: Rows<'c>,
    lazy: bool,
    read: Vec<Row>,
    buffered: Option<vec::IntoIter<Row>>,
    current: Option<PgRow>,
    beside: Option<Answer<'c, Outcome>>,
    control: Option<Answer<'c, ()>>,
    snapshot: Option<Snapshot<'c, PgExecutor>>,
    _reading: Reading<'c>,
}

/// A statement a [`PgCursor`] sends beside its rows, in flight.
type Answer<'c, T> = Pin<Box<dyn Future<Output = Result<T, PgError>> + Send + 'c>>;

impl PgCursor<'_> {
    /// Polls the snapshot's `BEGIN` (`begin`) or `COMMIT`, sending it
    /// first; ready at once without a snapshot, or when it is already
    /// open (`begin`) or not (`COMMIT`).
    fn poll_control(&mut self, cx: &mut Context<'_>, begin: bool) -> Poll<Result<(), PgError>> {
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
        snapshot.answered(&answer);

        Poll::Ready(answer)
    }

    /// Reads the rest of a result read from the wire, so that the client
    /// is free for another statement.
    fn poll_read_rest(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), PgError>> {
        while self.lazy && self.buffered.is_none() {
            let next = within_snapshot(self.snapshot.as_ref(), || self.rows.as_mut().poll_next(cx));

            match ready!(next) {
                Some(Ok(row)) => self.read.push(row),
                Some(Err(e)) => return Poll::Ready(Err(e)),
                None => self.buffered = Some(mem::take(&mut self.read).into_iter()),
            }
        }

        Poll::Ready(Ok(()))
    }
}

impl AsyncRowCursor for PgCursor<'_> {
    type Error = PgError;

    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn rupa_core::Row, PgError>>> {
        if let Err(e) = ready!(self.poll_control(cx, true)) {
            return Poll::Ready(Some(Err(e)));
        }

        let next = match &mut self.buffered {
            Some(rows) => rows.next().map(Ok),
            None => ready!(within_snapshot(self.snapshot.as_ref(), || {
                self.rows.as_mut().poll_next(cx)
            })),
        };

        Poll::Ready(lend(&mut self.current, next))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, PgError>>> {
        if self.beside.is_none() {
            let rendered = ready!(self.poll_read_rest(cx))
                .and_then(|()| Ok(rupa_sql::render_cached(statement, &self.exec.dialect)?));

            match rendered {
                Ok(rendered) => {
                    self.beside = Some(Box::pin(self.exec.beside(statement, rendered, expect)))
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

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), PgError>> {
        self.poll_control(cx, false)
    }
}

/// Where a declared cursor's stream is: the rows of the last `FETCH`, and
/// whether a full batch says more may follow.
struct Batches<'c> {
    exec: &'c PgExecutor,
    fetch: String,
    size: usize,
    rows: vec::IntoIter<Row>,
    more: bool,
}

impl Batches<'_> {
    /// Fetches the next batch.
    async fn fetch(&mut self) -> Result<(), PgError> {
        let rows = self.exec.fetch(&self.fetch).await?;

        self.more = rows.len() == self.size;
        self.rows = rows.into_iter();

        Ok(())
    }

    /// The next row, fetching the next batch when the last one is read and
    /// closing the cursor after the last row.
    async fn step(mut self) -> Result<Option<(Row, Self)>, PgError> {
        loop {
            if let Some(row) = self.rows.next() {
                return Ok(Some((row, self)));
            }

            if !self.more {
                self.exec.close_owed().await?;

                return Ok(None);
            }

            self.fetch().await?;
        }
    }
}

impl PgExecutor {
    /// Waits for the statements that passed their busy check, then sends
    /// what the connection owes.
    async fn ready(&self) -> Result<(), PgError> {
        self.gate.idle().await;
        self.clean_owed().await
    }

    /// Rows read from the wire as they arrive. The server answers with the
    /// first row, or the error the query failed with before it, only once it
    /// ran that far, so opening reads the first row.
    ///
    /// The stream is boxed because it moves after that read, and fused
    /// because reading past its end is an error.
    async fn lazy(
        &self,
        statement: Statement,
    ) -> Result<impl Stream<Item = Result<Row, PgError>> + Send, PgError> {
        self.ready().await?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let info = info(&statement, SqlText::from(rendered.reported()));

        let (first, rows) = self
            .observed(info, async {
                let prepared = self.prepare(&rendered.sql, rendered.keep).await?;
                let params = rendered.params.iter().map(Param);
                let rows = self.client.query_raw(&prepared, params).await?;
                let mut rows = Box::pin(rows.map_err(PgError::from).fuse());
                let first = rows.try_next().await?;

                Ok((first, rows))
            })
            .await
            .inspect_err(|_| self.statements.evict(&rendered.sql))?;

        let mut fetches = Fetches::of(info, &rendered.sql);
        let rows = rows.inspect_err(move |e| fetches.failed(e));

        Ok(stream::iter(first.map(Ok)).chain(rows))
    }

    /// Rows fetched `size` at a time through a server-side cursor, which
    /// the transaction the stream runs in keeps.
    ///
    /// The query is prepared (or found cached) for its parameter types, so
    /// `DECLARE` binds them in one round trip. It first runs in the first
    /// `FETCH`, which opening sends too; the cursor is recorded as open
    /// before that, so that its `CLOSE` is owed if the stream is dropped
    /// meanwhile.
    async fn declared(
        &self,
        statement: Statement,
        size: NonZeroUsize,
    ) -> Result<impl Stream<Item = Result<Row, PgError>> + Send + '_, PgError> {
        self.ready().await?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let info = info(&statement, SqlText::from(rendered.reported()));
        let batches = self
            .observed(info, async {
                let prepared = self.prepare(&rendered.sql, rendered.keep).await?;
                let id = self.cursor_ids.next();
                let declare = id.declare(&rendered.sql);
                let params = rendered
                    .params
                    .iter()
                    .map(Param)
                    .zip(prepared.params().iter().cloned());

                self.client
                    .query_typed_raw(&declare, params)
                    .and_then(|rows| rows.try_for_each(|_| async { Ok(()) }))
                    .await?;
                self.open_cursor.opened(id);

                let mut batches = Batches {
                    exec: self,
                    fetch: id.fetch(size),
                    size: size.get(),
                    rows: Vec::new().into_iter(),
                    more: true,
                };

                batches.fetch().await?;

                Ok(batches)
            })
            .await
            .inspect_err(|_| self.statements.evict(&rendered.sql))?;

        let mut fetches = Fetches::of(info, &rendered.sql);

        Ok(stream::try_unfold(batches, Batches::step).inspect_err(move |e| fetches.failed(e)))
    }

    /// The next batch of a declared cursor. A failure aborted the
    /// transaction, whose rollback closes the cursor.
    async fn fetch(&self, sql: &str) -> Result<Vec<Row>, PgError> {
        self.client.query_typed(sql, &[]).await.map_err(|e| {
            self.open_cursor.forget();

            e.into()
        })
    }

    /// Sends the `CLOSE` of the open cursor, if any: after a stream's last
    /// row, or owed by a dropped stream.
    pub(crate) async fn close_owed(&self) -> Result<(), PgError> {
        if let Some(id) = self.open_cursor.take() {
            self.client.batch_execute(&id.close()).await?;
        }

        Ok(())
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
        let declared = server_batch(DialectId::Postgres, &statement, batch, self.slot.is_open());
        let rows: Rows<'c> = match declared {
            None => Box::pin(self.lazy(statement).try_flatten_stream()),
            Some(size) => Box::pin(self.declared(statement, size).try_flatten_stream()),
        };

        Ok(PgCursor {
            exec: self,
            rows,
            lazy: declared.is_none(),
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
    /// batches come from a server-side cursor in the snapshot.
    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<PgCursor<'c>, PgError> {
        let snapshot = Snapshot::claim(self)?;
        let cursor = self.cursor(statement, expect, batch)?;

        Ok(PgCursor { snapshot, ..cursor })
    }
}
