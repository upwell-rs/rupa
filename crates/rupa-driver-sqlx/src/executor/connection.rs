//! The executor on one sqlx connection: its state, and what it owes the
//! connection.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::lock::{Mutex, MutexGuard};
use rupa_core::Dialect;
use rupa_core::asynchronous::{Tx, TxConnection};
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::lock::LockState;
use rupa_core::observe::{Report, Slow, SqlText, StatementInfo, Work, awaited};
use rupa_core::query::Expect;
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxSlot};
use rupa_sql::cursor::{CursorIds, OpenCursor};
use sqlx::Connection as _;

use super::transaction::lock_timed_out;
use crate::composites::Connection;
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
    pub(crate) conn: Mutex<Connection<DB>>,
    pub(crate) dialect: DB::Dialect,
    pub(super) pending: PendingRollback,
    pub(crate) locks: LockState,
    pub(crate) slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) cursor_ids: CursorIds,
    pub(crate) open_cursor: OpenCursor,
    pub(super) broken: AtomicBool,
    pub(crate) slow: Slow,
    #[cfg(feature = "migrations")]
    pub(crate) migration: DB::Migration,
}

impl<DB: Backend> SqlxExecutor<DB> {
    /// Wraps a connection.
    pub fn new(conn: DB::Connection) -> Self {
        let dialect = DB::Dialect::default();

        Self {
            conn: Mutex::new(Connection::new(conn)),
            locks: LockState::new(dialect.id()),
            dialect,
            pending: PendingRollback::default(),
            slot: TxSlot::default(),
            gate: Gate::new(),
            cursor_ids: CursorIds::default(),
            open_cursor: OpenCursor::default(),
            broken: AtomicBool::new(false),
            slow: Slow::default(),
            #[cfg(feature = "migrations")]
            migration: DB::Migration::default(),
        }
    }

    /// Connects to `url` with sqlx's defaults.
    pub async fn connect(url: &str) -> Result<Self, SqlxError> {
        Work::Connection(DB::Dialect::default().id())
            .awaited(async { Ok(Self::new(DB::Connection::connect(url).await?)) })
            .await
    }

    /// Reports a statement that runs for `threshold` or longer as slow. It
    /// has effect only with a feature that reports statements (`tracing` or
    /// `log`). A pool sets it from
    /// [`PoolConfig::slow_statement`](rupa_core::config::PoolConfig::slow_statement).
    pub fn with_slow_statement(mut self, threshold: Duration) -> Self {
        self.slow = Slow::from(Some(threshold));

        self
    }

    /// The underlying connection. Statements sent through it directly bypass
    /// the pending-rollback check; call [`clean`](TxConnection::clean)
    /// first.
    pub fn connection(&mut self) -> &mut DB::Connection {
        &mut self.conn.get_mut().raw
    }

    /// The underlying connection.
    pub fn into_inner(self) -> DB::Connection {
        self.conn.into_inner().raw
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
        let mut conn = self.admitted().await?;

        Work::script(self.dialect.id(), self.slow)
            .awaited(self.send_script(&mut conn, sql))
            .await
    }

    /// Runs a script as [`script`](Self::script) does, without reporting it.
    #[cfg(feature = "pool")]
    pub(crate) async fn run_script(&self, sql: &str) -> Result<(), SqlxError> {
        let mut conn = self.admitted().await?;

        self.send_script(&mut conn, sql).await
    }

    /// Sends a script on the locked `conn`.
    async fn send_script(&self, conn: &mut DB::Connection, sql: &str) -> Result<(), SqlxError> {
        DB::script(conn, sql).await.map_err(|e| self.failed(e))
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
    pub(super) async fn lock(
        &self,
    ) -> Result<Admitted<'_, MutexGuard<'_, Connection<DB>>>, SqlxError> {
        let running = self.gate.statement()?;

        Ok(running.hold(self.conn.lock().await))
    }

    /// The [locked](Self::lock) connection, with what it owes sent: ready for
    /// one statement or script, whose report starts only after this.
    async fn admitted(&self) -> Result<Admitted<'_, MutexGuard<'_, Connection<DB>>>, SqlxError> {
        let mut conn = self.lock().await?;

        self.clean_on(&mut conn).await?;

        Ok(conn)
    }

    /// Sends what the connection owes on the locked `conn`: a dropped
    /// transaction's rollback, a dropped stream's `CLOSE`, then the lock
    /// releases. Fails on a poisoned connection; a release that fails, or
    /// whose future is cancelled, poisons it.
    pub(crate) async fn clean_on(&self, conn: &mut Connection<DB>) -> Result<(), SqlxError> {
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
    pub(super) async fn rollback_owed(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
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
    pub(super) async fn release_owed(&self, conn: &mut Connection<DB>) -> Result<(), SqlxError> {
        self.locks.usable()?;

        while let Some(owed) = self.locks.take() {
            match self.release(conn, &owed.statement()).await {
                Ok(()) => owed.sent(),
                Err(e) => {
                    owed.failed(&e);

                    return Err(e);
                }
            }
        }

        Ok(())
    }

    /// Sends an owed lock release on the locked `conn`; its answer is
    /// irrelevant.
    async fn release(
        &self,
        conn: &mut Connection<DB>,
        statement: &Statement,
    ) -> Result<(), SqlxError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let info = self.info(statement, SqlText::from(rendered.reported()));
        let run = self.run_rendered(conn, &rendered, Expect::Exists);

        awaited(info, self.slow, run).await.map(drop)
    }

    pub(crate) async fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, SqlxError> {
        let mut conn = self.admitted().await?;
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let sending = self.locks.before(statement);
        let info = self.info(statement, SqlText::from(rendered.reported()));
        let send = async {
            lock_timed_out(
                statement,
                self.run_rendered(&mut conn, &rendered, expect).await,
            )
        };
        let result = report.awaited(info, self.slow, send).await;

        sending.after(result)
    }

    /// What is reported about `statement`, sent as `sql`.
    pub(crate) fn info<'a>(&self, statement: &Statement, sql: SqlText<'a>) -> StatementInfo<'a> {
        StatementInfo::new(self.dialect.id(), statement, sql)
    }

    pub(crate) fn failed(&self, e: impl Into<SqlxError>) -> SqlxError {
        let e = e.into();

        if e.is_fatal() {
            self.broken.store(true, Ordering::Release);
        }

        e
    }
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
