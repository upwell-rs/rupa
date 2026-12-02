//! Streamed results on [`PgExecutor`]: its async `Portal`, the cursor it
//! reads with, and the `CLOSE` a dropped one leaves owed.

use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, ready};
use std::vec;

use futures_util::stream::{self, Stream};
use futures_util::{TryFutureExt, TryStreamExt};
use rupa_core::RowError;
use rupa_core::asynchronous::Portal;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::AsyncRowCursor;
use rupa_core::tx::Reading;
use tokio_postgres::Row;

use crate::PgExecutor;
use crate::cursor::{CursorId, lend, server_batch};
use crate::shared::{Param, PgError, PgRow};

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
/// The statement is sent on the first poll. The cursor allocates once,
/// for the future that opens it and the rows it reads.
pub struct PgCursor<'c> {
    _reading: Reading<'c>,
    rows: Rows<'c>,
    current: Option<PgRow>,
}

impl AsyncRowCursor for PgCursor<'_> {
    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn rupa_core::Row, RowError>>> {
        let next = ready!(self.rows.as_mut().poll_next(cx));

        Poll::Ready(lend(&mut self.current, next))
    }
}

/// The server-side cursor open on a connection, if any: set once its
/// `DECLARE` was answered, taken before its `CLOSE` is sent. Once the
/// stream that declared it is gone, a cursor still recorded is a `CLOSE`
/// the connection owes.
#[derive(Debug)]
pub(crate) struct OpenCursor(AtomicU64);

impl OpenCursor {
    const NONE: u64 = u64::MAX;

    fn opened(&self, id: CursorId) {
        self.0.store(id.get(), Ordering::Relaxed);
    }

    /// The recorded cursor, no longer recorded: whoever takes it sends its
    /// `CLOSE`, so concurrent statements never close it twice.
    pub(crate) fn take(&self) -> Option<CursorId> {
        match self.0.swap(Self::NONE, Ordering::Relaxed) {
            Self::NONE => None,
            id => Some(CursorId::from_raw(id)),
        }
    }

    /// Forgets the cursor: the transaction it lived in ended, or aborted,
    /// which closes it.
    pub(crate) fn forget(&self) {
        self.0.store(Self::NONE, Ordering::Relaxed);
    }

    pub(crate) fn is_open(&self) -> bool {
        self.0.load(Ordering::Relaxed) != Self::NONE
    }
}

impl Default for OpenCursor {
    fn default() -> Self {
        Self(AtomicU64::new(Self::NONE))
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

            let rows = self.exec.fetch(&self.fetch).await?;

            self.more = rows.len() == self.size;
            self.rows = rows.into_iter();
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

    /// Rows read from the wire as they arrive.
    async fn lazy(
        &self,
        statement: Statement,
    ) -> Result<impl Stream<Item = Result<Row, PgError>> + Send, PgError> {
        self.ready().await?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let prepared = self.prepare(&rendered.sql).await?;
        let params = rendered.params.iter().map(Param);

        match self.client.query_raw(&prepared, params).await {
            Ok(rows) => Ok(rows.map_err(PgError::from)),
            Err(e) => {
                self.statements.evict(&rendered.sql);

                Err(e.into())
            }
        }
    }

    /// Rows fetched `size` at a time through a server-side cursor, which
    /// the transaction the stream runs in keeps.
    ///
    /// The query is prepared (or found cached) for its parameter types, so
    /// `DECLARE` binds them in one round trip.
    async fn declared(
        &self,
        statement: Statement,
        size: NonZeroUsize,
    ) -> Result<impl Stream<Item = Result<Row, PgError>> + Send + '_, PgError> {
        self.ready().await?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let prepared = self.prepare(&rendered.sql).await?;
        let id = self.cursor_ids.next();
        let declare = id.declare(&rendered.sql);
        let params = rendered
            .params
            .iter()
            .map(Param)
            .zip(prepared.params().iter().cloned());
        let declared = self
            .client
            .query_typed_raw(&declare, params)
            .and_then(|rows| rows.try_for_each(|_| async { Ok(()) }))
            .await;

        if let Err(e) = declared {
            self.statements.evict(&rendered.sql);

            return Err(e.into());
        }

        self.open_cursor.opened(id);

        let batches = Batches {
            exec: self,
            fetch: id.fetch(size),
            size: size.get(),
            rows: Vec::new().into_iter(),
            more: true,
        };

        Ok(stream::try_unfold(batches, Batches::step))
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
        let rows: Rows<'c> = match server_batch(&statement, batch, self.slot.is_open()) {
            None => Box::pin(self.lazy(statement).try_flatten_stream()),
            Some(size) => Box::pin(self.declared(statement, size).try_flatten_stream()),
        };

        Ok(PgCursor {
            _reading: reading,
            rows,
            current: None,
        })
    }
}
