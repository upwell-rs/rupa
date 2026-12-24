//! Opening the rows a [`SqlxCursor`](super::SqlxCursor) reads, lazily or
//! through a server-side cursor, and the statements it sends beside them.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::vec;

use futures_util::lock::MutexGuard;
use futures_util::stream::{self, Stream};
use futures_util::{StreamExt as _, TryStreamExt};
use rupa_core::exec::Outcome;
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::observe::{Fetches, SqlText, StatementInfo, awaited};
use rupa_core::query::Expect;
use rupa_sql::CachedSql;

use crate::composites::Connection;
use crate::executor::arguments;
use crate::{Backend, SqlxError, SqlxExecutor};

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
    pub(super) async fn beside(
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
    pub(super) async fn snapshot_control(&self, statement: TxStatement) -> Result<(), SqlxError> {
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
    pub(super) async fn lazy(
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

        let mut fetches = Fetches::of(info, &rendered.sql);
        let rows = rows.inspect_err(move |e| fetches.failed(e));

        Ok(stream::iter(first.map(Ok)).chain(rows))
    }

    /// Rows fetched `size` at a time through a server-side cursor, which
    /// the transaction the stream runs in keeps. `DECLARE` binds the
    /// query's parameters, and the first `FETCH` runs the query, so opening
    /// sends both. A `FETCH` cancelled in flight leaves the `CLOSE` owed.
    pub(super) async fn declared(
        &self,
        statement: Statement,
        size: NonZeroUsize,
    ) -> Result<impl Stream<Item = Result<DB::Row, SqlxError>> + Send + '_, SqlxError> {
        let mut conn = self.ready().await?;
        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let id = self.cursor_ids.next();
        let info = self.info(&statement, SqlText::from(rendered.reported()));
        let fetch = Arc::from(id.fetch(size));
        let rows = awaited(info, self.slow, async {
            let args = arguments(&mut conn, &rendered.params)
                .await
                .map_err(|e| self.failed(e))?;

            DB::fetch_once(&mut conn, Arc::from(id.declare(&rendered.sql)), args)
                .await
                .map_err(|e| self.failed(e))?;
            self.open_cursor.opened(id);

            self.fetch(&mut conn, &fetch).await
        })
        .await?;

        drop(conn);

        let batches = Batches {
            exec: self,
            fetch,
            size: size.get(),
            more: rows.len() == size.get(),
            rows: rows.into_iter(),
        };

        let mut fetches = Fetches::of(info, &rendered.sql);

        Ok(stream::try_unfold(batches, Batches::step).inspect_err(move |e| fetches.failed(e)))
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
