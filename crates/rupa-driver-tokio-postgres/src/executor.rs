//! The executor on one `tokio_postgres::Client`, and its transactions.

use std::future::Future;
use std::sync::Arc;

use futures_util::lock::Mutex;
use futures_util::{StreamExt, TryStreamExt, pin_mut};
use postgres_types::ToSql;
use rupa_core::asynchronous::{Executor, Transactional, Tx, TxConnection};
use rupa_core::error::ResultError;
use rupa_core::exec::{Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::prepared::Bound;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::tx::{Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{DialectId, DynPortal, Postgres};
use rupa_sql::CachedSql;
use rupa_sql::cursor::{CursorIds, OpenCursor};

use crate::shared::{Param, ParamRef, PgError, PgRows, StatementCache, lock_timed_out};

/// A transaction (or savepoint) on a [`PgExecutor`]. Dropped while open, it
/// leaves the rollback to the executor (see the crate docs).
pub type PgTx<'t> = Tx<&'t PgExecutor>;

/// Executes queries on a `tokio_postgres::Client`. The client pipelines
/// concurrent statements itself, so the executor, and a transaction on it,
/// is shared by reference without a lock; only an owed rollback is sent
/// under one, so concurrent statements send it once.
///
/// It streams results too (`query.execute(&tx)` on a streamed query, see [`PgCursor`](crate::PgCursor)).
pub struct PgExecutor {
    pub(crate) client: tokio_postgres::Client,
    pub(crate) dialect: Postgres,
    pending: PendingRollback,
    rolling_back: Mutex<()>,
    locks: LockState,
    pub(crate) slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) cursor_ids: CursorIds,
    pub(crate) open_cursor: OpenCursor,
    pub(crate) statements: StatementCache,
    #[cfg(feature = "migrations")]
    pub(crate) migration: rupa_migrate::protocol::postgres::State,
}

/// Whether a prepared statement stays in the statement cache.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Keep {
    /// Kept for later calls with the same text.
    Cached,
    /// Prepared for one call and dropped after it.
    Once,
}

impl From<bool> for Keep {
    /// `CachedSql::reusable` as a choice.
    fn from(reusable: bool) -> Self {
        if reusable { Self::Cached } else { Self::Once }
    }
}

impl PgExecutor {
    /// Wraps a connected client. The client's connection future must be
    /// driven (usually `tokio::spawn(connection)`).
    pub fn new(client: tokio_postgres::Client) -> Self {
        Self {
            client,
            dialect: Postgres,
            pending: PendingRollback::default(),
            rolling_back: Mutex::new(()),
            locks: LockState::new(DialectId::Postgres),
            slot: TxSlot::default(),
            gate: Gate::new(),
            cursor_ids: CursorIds::default(),
            open_cursor: OpenCursor::default(),
            statements: StatementCache::default(),
            #[cfg(feature = "migrations")]
            migration: rupa_migrate::protocol::postgres::State::default(),
        }
    }

    /// Keeps at most `capacity` prepared statements (`0`: prepare every
    /// query anew).
    pub fn with_statement_cache_size(self, capacity: usize) -> Self {
        self.statements.set_capacity(capacity);
        self
    }

    /// The underlying client. Statements sent through it directly bypass the
    /// pending-rollback check; call [`clean`](TxConnection::clean) first.
    pub fn client(&self) -> &tokio_postgres::Client {
        &self.client
    }

    /// The underlying client.
    pub fn into_inner(self) -> tokio_postgres::Client {
        self.client
    }

    /// The prepared-statement cache, e.g. to clear it after changing the
    /// schema through [`client`](Self::client).
    pub fn statement_cache(&self) -> &StatementCache {
        &self.statements
    }

    /// The prepared statement for `sql`, from the cache or prepared now.
    ///
    /// SQL to prepare `Keep::Once` (it holds a name or text made at run time)
    /// is prepared without a lookup and not kept: dropping the statement
    /// closes it on the server.
    pub(crate) async fn prepare(
        &self,
        sql: &Arc<str>,
        keep: Keep,
    ) -> Result<tokio_postgres::Statement, PgError> {
        if matches!(keep, Keep::Once) {
            return Ok(self.client.prepare(sql).await?);
        }

        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement);
        }

        let statement = self.client.prepare(sql).await?;
        self.statements.insert(sql.clone(), statement.clone());
        Ok(statement)
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    ///
    /// The statement may be stale; prepare it afresh next time.
    pub(crate) async fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let _running = self.gate.statement()?;

        self.clean_owed().await?;
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let prepared = self
            .prepare(&rendered.sql, rendered.reusable.into())
            .await?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let sending = self.locks.before(statement);
        // A timed lock wait that ran out is an answer, not a failure: the
        // statement is fine, so it stays cached.
        let result = lock_timed_out(statement, self.query(&prepared, &params, expect).await);
        if result.is_err() {
            self.statements.evict(&rendered.sql);
        }

        sending.after(result)
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    pub(crate) async fn dispatch_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let _running = self.gate.statement()?;

        self.clean_owed().await?;
        let rendered = bound.prepared(DialectId::Postgres, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let params: Vec<ParamRef<'_>> = rendered
            .values(bound.values())
            .map_err(ResultError::from)?
            .map(ParamRef)
            .collect();
        let prepared = self.prepare(rendered.sql(), Keep::Cached).await?;
        let sending = self.locks.before(bound.statement());
        let result = lock_timed_out(
            bound.statement(),
            self.query(&prepared, &params, expect).await,
        );
        if result.is_err() {
            self.statements.evict(rendered.sql());
        }

        sending.after(result)
    }

    async fn query<P: ToSql + Sync>(
        &self,
        statement: &tokio_postgres::Statement,
        params: &[P],
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
        if expect == Expect::Affected {
            return Ok(Outcome::Affected(
                self.client.execute(statement, &refs).await?,
            ));
        }

        let rows = match expect.fetch_limit() {
            None => self.client.query(statement, &refs).await?,
            Some(limit) => {
                let stream = self.client.query_raw(statement, refs).await?;
                pin_mut!(stream);
                stream.take(limit).try_collect().await?
            }
        };
        Ok(Outcome::Rows(Box::new(PgRows::new(rows))))
    }
}

impl PgExecutor {
    /// Runs `rendered` beside an open cursor, whose reading guard stands
    /// in for the busy check.
    pub(crate) async fn beside(
        &self,
        rendered: CachedSql,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let prepared = self
            .prepare(&rendered.sql, rendered.reusable.into())
            .await?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let result = self.query(&prepared, &params, expect).await;

        if result.is_err() {
            self.statements.evict(&rendered.sql);
        }

        result
    }

    /// Sends the `BEGIN` or `COMMIT` of the snapshot an open cursor owns,
    /// after what the connection owes; the cursor's reading guard stands
    /// in for the busy check.
    pub(crate) async fn snapshot_control(&self, statement: TxStatement) -> Result<(), PgError> {
        self.gate.idle().await;
        self.clean_owed().await?;

        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;

        self.client.batch_execute(&sql).await?;
        self.locks.after_control(&statement);

        Ok(())
    }

    /// Sends what the connection owes: a dropped transaction's rollback, a
    /// dropped stream's `CLOSE`, then the lock releases.
    pub(crate) async fn clean_owed(&self) -> Result<(), PgError> {
        self.rollback_owed().await?;
        self.close_owed().await?;
        self.release_owed().await
    }

    /// Sends the rollback a dropped transaction owes. Fails on a poisoned
    /// connection.
    ///
    /// Statements share the executor across tasks, so the rollback is sent
    /// under `rolling_back` and stays owed until answered: a concurrent
    /// caller waits for it rather than sending it again, which would name
    /// the savepoint it released and abort the transaction around it. One
    /// cancelled in flight poisons the connection.
    ///
    /// The rollback closes the cursor a dropped stream left open in the
    /// transaction (or savepoint), so its `CLOSE` is no longer owed.
    async fn rollback_owed(&self) -> Result<(), PgError> {
        self.locks.usable()?;

        if !self.pending.is_pending() {
            return Ok(());
        }

        let _rolling_back = self.rolling_back.lock().await;

        self.locks.usable()?;

        let Some(owed) = self.pending.owed(&self.locks) else {
            return Ok(());
        };
        let sql = rupa_sql::render_tx(&owed.statement(), &self.dialect);
        let result = match sql {
            Ok(sql) => self.client.batch_execute(&sql).await.map_err(PgError::from),
            Err(e) => Err(e.into()),
        };

        match result {
            Ok(()) => {
                owed.sent();
                self.open_cursor.forget();
            }
            Err(e) => {
                owed.failed();

                return Err(e);
            }
        }

        Ok(())
    }

    /// Sends the owed lock releases. One the database refuses (in an
    /// aborted transaction) stays owed; one that loses its answer, or whose
    /// future is cancelled, poisons the connection.
    async fn release_owed(&self) -> Result<(), PgError> {
        self.locks.usable()?;

        while let Some(owed) = self.locks.take() {
            match self.release(&owed.statement()).await {
                Ok(_) => owed.sent(),
                Err(e) => {
                    owed.failed(&e);

                    return Err(e);
                }
            }
        }

        Ok(())
    }

    /// Sends an owed lock release; its answer is irrelevant.
    async fn release(&self, statement: &Statement) -> Result<(), PgError> {
        let rendered = rupa_sql::render(statement, &self.dialect)?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();

        self.client.query(&rendered.sql, &refs).await?;

        Ok(())
    }
}

impl std::fmt::Debug for PgExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgExecutor")
            .field("closed", &self.client.is_closed())
            .field("dirty", &self.is_dirty())
            .field("cached_statements", &self.statements.len())
            .finish_non_exhaustive()
    }
}

impl Engine for PgExecutor {
    type Mode = Awaited;
}

impl Executor for PgExecutor {
    type Dialect = Postgres;
    type Error = PgError;

    fn dialect(&self) -> &Postgres {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, PgError>> + Send {
        rupa_core::asynchronous::run_connection(self, query)
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch(statement, expect).await
    }

    async fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch_bound(bound, expect).await
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

impl TxConnection for PgExecutor {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// ROLLBACK in an aborted transaction must not wait for a release the
    /// server refuses, and a release that fails once the transaction ended
    /// must not report it as failed (it stays owed or poisons).
    ///
    /// A `CLOSE` a dropped stream owes is sent first, except before a
    /// commit or rollback, which closes the cursor itself.
    async fn control(&self, statement: TxStatement) -> Result<(), PgError> {
        let _running = self.gate.statement()?;

        self.rollback_owed().await?;

        match statement {
            TxStatement::Commit | TxStatement::Rollback | TxStatement::RollbackToSavepoint(_) => {
                self.open_cursor.forget()
            }
            _ => self.close_owed().await?,
        }

        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;
        self.client.batch_execute(&sql).await?;
        self.locks.after_control(&statement);
        let _dirty_on_failure = self.release_owed().await;
        Ok(())
    }

    fn defer_rollback(&self, depth: u32) {
        self.pending.defer(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.locks.defer(key);
    }

    fn poison(&self) {
        self.locks.poison();
    }

    /// A `CLOSE` counts once the stream that declared the cursor is gone.
    fn is_dirty(&self) -> bool {
        self.pending.is_pending()
            || self.locks.is_pending()
            || (self.open_cursor.is_open() && !self.gate.is_reading())
    }

    fn owes_lock_release(&self) -> bool {
        self.locks.owes_release(self.pending.is_pending())
    }

    /// Whether a migration run left state on the connection, so pools must
    /// discard it.
    fn holds_session_state(&self) -> bool {
        #[cfg(feature = "migrations")]
        let active = self.migration.is_active();
        #[cfg(not(feature = "migrations"))]
        let active = false;

        active
    }

    /// Statements pipeline without a lock, so each owed release is taken
    /// before it is sent: two concurrent cleans never send the same one. A
    /// release that fails, or whose clean is cancelled, poisons the
    /// connection.
    async fn clean(&self) -> Result<(), PgError> {
        let _running = self.gate.statement()?;

        self.clean_owed().await
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for PgExecutor {
    type Tx<'t> = PgTx<'t>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<PgTx<'_>, PgError>> + Send {
        Tx::begin(self, options)
    }
}
