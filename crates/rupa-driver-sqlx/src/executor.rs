//! The executor on one sqlx connection, and its transactions.

use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::lock::{Mutex, MutexGuard};
use rupa_core::asynchronous::{Executor, Transactional, Tx, TxConnection};
use rupa_core::exec::{Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{Dialect, DynPortal, Value};
use rupa_sql::CachedSql;
use rupa_sql::cursor::{CursorIds, OpenCursor};
use sqlx::{Arguments as _, Connection as _};

use crate::composites::Composites;
#[cfg(feature = "migrations")]
use crate::migrations;
use crate::rows::SqlxRows;
use crate::{Backend, SqlxError};

/// A transaction (or savepoint) on a [`SqlxExecutor`]. Dropped while open, it
/// leaves the rollback to the executor (see the crate docs).
pub type SqlxTx<'t, DB> = Tx<&'t SqlxExecutor<DB>>;

/// Executes queries on one sqlx connection.
///
/// sqlx runs a statement through `&mut` on its connection, so the executor
/// holds it behind an async lock, taken for each statement. That makes a
/// single executor, and a transaction on it, shareable by reference across
/// tasks; prefer [`SqlxPool`](crate::SqlxPool) when tasks query concurrently.
pub struct SqlxExecutor<DB: Backend> {
    pub(crate) conn: Mutex<DB::Connection>,
    pub(crate) dialect: DB::Dialect,
    pending: PendingRollback,
    pub(crate) locks: LockState,
    pub(crate) slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) cursor_ids: CursorIds,
    pub(crate) open_cursor: OpenCursor,
    pub(crate) composites: Composites,
    broken: AtomicBool,
    #[cfg(feature = "migrations")]
    pub(crate) migration: DB::Migration,
}

impl<DB: Backend> SqlxExecutor<DB> {
    /// Wraps a connection.
    pub fn new(conn: DB::Connection) -> Self {
        let dialect = DB::Dialect::default();

        Self {
            conn: Mutex::new(conn),
            locks: LockState::new(dialect.id()),
            dialect,
            pending: PendingRollback::default(),
            slot: TxSlot::default(),
            gate: Gate::new(),
            cursor_ids: CursorIds::default(),
            open_cursor: OpenCursor::default(),
            composites: Composites::default(),
            broken: AtomicBool::new(false),
            #[cfg(feature = "migrations")]
            migration: DB::Migration::default(),
        }
    }

    /// Connects to `url` with sqlx's defaults.
    pub async fn connect(url: &str) -> Result<Self, SqlxError> {
        Ok(Self::new(DB::Connection::connect(url).await?))
    }

    /// The underlying connection. Statements sent through it directly bypass
    /// the pending-rollback check; call [`clean`](TxConnection::clean)
    /// first.
    pub fn connection(&mut self) -> &mut DB::Connection {
        self.conn.get_mut()
    }

    /// The underlying connection.
    pub fn into_inner(self) -> DB::Connection {
        self.conn.into_inner()
    }

    /// The number of prepared statements sqlx keeps for this connection.
    pub fn cached_statements(&mut self) -> usize {
        self.conn.get_mut().cached_statements_size()
    }

    /// Whether a statement failed in a way that leaves the connection
    /// unusable (see [`SqlxError::is_fatal`]). Pools discard such
    /// connections.
    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    /// Runs a `;`-separated script without binding or preparing, e.g. DDL
    /// or fixtures. Sends an owed rollback first.
    ///
    /// PostgreSQL and SQLite run it as one simple query, split by the
    /// database. MySQL runs it statement by statement, split as
    /// `rupa_driver_mysql::MySqlExecutor::script` splits it: quotes and
    /// comments stay whole, `DELIMITER` lines set another terminator, and
    /// what cannot be split exactly fails with [`SqlxError::Script`] before
    /// anything is sent.
    pub async fn script(&self, sql: &str) -> Result<(), SqlxError> {
        let mut conn = self.lock().await?;

        self.clean_on(&mut conn).await?;

        let result = DB::script(&mut conn, sql).await;

        result.map_err(|e| self.failed(e))
    }

    /// The busy gate statements and streams share. Not part of the stable
    /// API: for tests that pin down the busy contract.
    #[doc(hidden)]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    /// The connection, for one statement; `Err(TxError::Busy)` while a
    /// streamed result is open.
    ///
    /// The statement counts itself running before its busy check and until
    /// the connection is released (or its future is dropped), so a stream
    /// that opens meanwhile waits for it before taking the lock (see
    /// `Gate`): a statement either fails at once or finishes first, and
    /// never waits for a stream.
    async fn lock(&self) -> Result<Admitted<'_, MutexGuard<'_, DB::Connection>>, SqlxError> {
        let running = self.gate.statement()?;

        Ok(running.hold(self.conn.lock().await))
    }

    /// Sends what the connection owes on the locked `conn`: a dropped
    /// transaction's rollback, a dropped stream's `CLOSE`, then the lock
    /// releases. Fails on a poisoned connection; a release that fails, or
    /// whose future is cancelled, poisons it.
    pub(crate) async fn clean_on(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        self.rollback_owed(conn).await?;
        self.close_owed(conn).await?;
        self.release_owed(conn).await
    }

    /// Sends the `CLOSE` of the open server-side cursor, if any, on the
    /// locked `conn`: after a stream's last row, or owed by a dropped one.
    pub(crate) async fn close_owed(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        if let Some(id) = self.open_cursor.take() {
            DB::script(conn, &id.close())
                .await
                .map_err(|e| self.failed(e))?;
        }

        Ok(())
    }

    /// Sends the rollback a dropped transaction owes, on the locked `conn`.
    /// Fails on a poisoned connection; one cancelled in flight poisons it,
    /// as sending it again could name a savepoint it already released.
    async fn rollback_owed(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        self.locks.usable()?;

        let Some(owed) = self.pending.owed(&self.locks) else {
            return Ok(());
        };
        let result = match rupa_sql::render_tx(&owed.statement(), &self.dialect) {
            Ok(sql) => DB::script(conn, &sql).await.map_err(|e| self.failed(e)),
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

    /// Sends the owed lock releases on the locked `conn`. One the database
    /// refuses stays owed; one that loses its answer, or whose future is
    /// cancelled, poisons the connection.
    async fn release_owed(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        self.locks.usable()?;

        while let Some(owed) = self.locks.take() {
            match self.run_on(conn, &owed.statement(), Expect::Exists).await {
                Ok(_) => owed.sent(),
                Err(e) => {
                    owed.failed(&e);

                    return Err(e);
                }
            }
        }

        Ok(())
    }

    pub(crate) async fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let mut conn = self.lock().await?;

        self.clean_on(&mut conn).await?;
        let sending = self.locks.before(statement);
        let result = lock_timed_out(statement, self.run_on(&mut conn, statement, expect).await);

        sending.after(result)
    }

    /// Runs `statement` on the locked `conn`. Rendered SQL is cached by
    /// statement shape; sqlx caches prepared statements by SQL text: a
    /// repeated query skips both.
    async fn run_on(
        &self,
        conn: &mut DB::Connection,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        self.run_rendered(conn, rendered, expect).await
    }

    /// Runs the `rendered` statement on the locked `conn`.
    pub(crate) async fn run_rendered(
        &self,
        conn: &mut DB::Connection,
        rendered: CachedSql,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let args = arguments::<DB>(conn, &self.composites, &rendered.params).await?;
        let result = if expect == Expect::Affected {
            DB::execute(conn, rendered.sql, args, rendered.keep)
                .await
                .map(Outcome::Affected)
        } else {
            DB::fetch(
                conn,
                rendered.sql,
                args,
                rendered.keep,
                expect.fetch_limit(),
            )
            .await
            .map(|rows| Outcome::Rows(Box::new(SqlxRows::<DB>::new(rows))))
        };

        result.map_err(|e| self.failed(e))
    }

    pub(crate) fn failed(&self, e: impl Into<SqlxError>) -> SqlxError {
        let e = e.into();

        if e.is_fatal() {
            self.broken.store(true, Ordering::Release);
        }

        e
    }
}

/// `values` bound in order, once their composite types are checked on
/// `conn`.
pub(crate) async fn arguments<DB: Backend>(
    conn: &mut DB::Connection,
    composites: &Composites,
    values: &[Value],
) -> Result<DB::Arguments, SqlxError> {
    let mut args = DB::Arguments::default();

    DB::resolve(conn, composites, values).await?;
    args.reserve(values.len(), 0);

    for value in values {
        DB::bind(&mut args, value, composites).map_err(sqlx::Error::Encode)?;
    }

    Ok(args)
}

/// The statement count is left out while a statement holds the connection.
impl<DB: Backend> fmt::Debug for SqlxExecutor<DB> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cached = self
            .conn
            .try_lock()
            .map(|conn| conn.cached_statements_size());

        f.debug_struct("SqlxExecutor")
            .field("database", &DB::NAME)
            .field("dirty", &self.is_dirty())
            .field("broken", &self.is_broken())
            .field("cached_statements", &cached)
            .finish_non_exhaustive()
    }
}

impl<DB: Backend> Engine for SqlxExecutor<DB> {
    type Mode = Awaited;
}

impl<DB: Backend> Executor for SqlxExecutor<DB> {
    type Dialect = DB::Dialect;
    type Error = SqlxError;

    fn dialect(&self) -> &DB::Dialect {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, SqlxError>> + Send {
        rupa_core::asynchronous::run_connection(self, query)
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqlxError> {
        #[cfg(feature = "migrations")]
        migrations::Engine::outside_run(&self.migration)?;

        self.dispatch(statement, expect).await
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

impl<DB: Backend> TxConnection for SqlxExecutor<DB> {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// release that fails once the transaction ended must not report it
    /// as failed. It stays owed or poisons the connection, which stays
    /// dirty for its pool.
    ///
    /// A `CLOSE` a dropped stream owes is sent first, except before a
    /// commit or rollback, which closes the cursor itself.
    async fn control(&self, statement: TxStatement) -> Result<(), SqlxError> {
        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;
        let mut conn = self.lock().await?;

        self.rollback_owed(&mut conn).await?;

        match statement {
            TxStatement::Commit | TxStatement::Rollback | TxStatement::RollbackToSavepoint(_) => {
                self.open_cursor.forget()
            }
            _ => self.close_owed(&mut conn).await?,
        }

        let result = DB::script(&mut conn, &sql).await;

        result.map_err(|e| self.failed(e))?;
        self.locks.after_control(&statement);

        let _dirty_on_failure = self.release_owed(&mut conn).await;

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
        let active = migrations::Engine::is_active(&self.migration);
        #[cfg(not(feature = "migrations"))]
        let active = false;

        active
    }

    async fn clean(&self) -> Result<(), SqlxError> {
        if !self.is_dirty() {
            return Ok(());
        }

        self.clean_on(&mut *self.lock().await?).await
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

/// `result` of `statement`, with PostgreSQL's `lock_timeout` (SQLSTATE
/// `55P03`) that a timed advisory-lock wait sets for itself as the `false`
/// answer every engine gives, so it becomes `TxError::LockTimeout`.
fn lock_timed_out(
    statement: &Statement,
    result: Result<Outcome, SqlxError>,
) -> Result<Outcome, SqlxError> {
    let timed_out = result
        .as_ref()
        .err()
        .and_then(SqlxError::as_sqlx)
        .is_some_and(|e| {
            e.as_database_error()
                .and_then(|e| e.code())
                .is_some_and(|code| code == "55P03")
        });

    match result {
        Err(e) if timed_out => LockState::timed_out(statement).ok_or(e),
        result => result,
    }
}

impl<DB: Backend> Transactional for SqlxExecutor<DB> {
    type Tx<'t> = SqlxTx<'t, DB>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<SqlxTx<'_, DB>, SqlxError>> + Send {
        Tx::begin(self, options)
    }
}
