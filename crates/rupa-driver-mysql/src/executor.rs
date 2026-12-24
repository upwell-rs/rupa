//! The executor on one `mysql::Conn`, and its transactions.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::observe::{self, Slow, SqlText, StatementInfo};
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{DialectId, DynPortal, MySql};
use rupa_sql::CachedSql;

use crate::MySqlError;
use crate::statement::{once, read, script};
use crate::value::params;

/// A transaction (or savepoint) on a [`MySqlExecutor`]. Rolled back when
/// dropped without `commit`.
pub type MySqlTx<'t> = Tx<&'t MySqlExecutor>;

/// Adds the connection setting RUPA relies on (`CLIENT_FOUND_ROWS`; see the
/// crate docs) to `opts`.
pub fn found_rows(opts: impl Into<mysql::Opts>) -> mysql::OptsBuilder {
    let opts: mysql::Opts = opts.into();
    let flags =
        opts.get_additional_capabilities() | mysql::consts::CapabilityFlags::CLIENT_FOUND_ROWS;
    mysql::OptsBuilder::from_opts(opts).additional_capabilities(flags)
}

/// Whether a statement sent for the executor is reported to the
/// application.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Report {
    /// The application's own statement.
    Observed,
    /// Housekeeping and migrations, which are not reported.
    Silent,
}

/// Executes queries on a `mysql::Conn`, one statement at a time.
///
/// It streams results too (`query.execute(&tx)` on a streamed query, see [`MySqlCursor`](crate::MySqlCursor)).
pub struct MySqlExecutor {
    conn: Mutex<mysql::Conn>,
    pub(crate) dialect: MySql,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) slow: Slow,
    #[cfg(feature = "migrations")]
    pub(crate) migration: rupa_migrate::protocol::mysql::State,
}

impl MySqlExecutor {
    /// Wraps a connection opened with `CLIENT_FOUND_ROWS` (see [`found_rows`]).
    pub fn new(conn: mysql::Conn) -> Self {
        Self {
            conn: Mutex::new(conn),
            dialect: MySql,
            pending: PendingRollback::default(),
            locks: LockState::new(DialectId::MySql),
            slot: TxSlot::default(),
            gate: Gate::new(),
            slow: Slow::default(),
            #[cfg(feature = "migrations")]
            migration: rupa_migrate::protocol::mysql::State::default(),
        }
    }

    /// Connects with `opts` plus the settings RUPA relies on.
    pub fn connect(opts: impl Into<mysql::Opts>) -> Result<Self, MySqlError> {
        Ok(Self::new(mysql::Conn::new(found_rows(opts))?))
    }

    /// Reports statements that run for `threshold` or longer as slow. For a
    /// connection opened without a pool: a pool sets its
    /// [`PoolConfig::slow_statement`](rupa_core::config::PoolConfig::slow_statement)
    /// on the connections it opens. It has effect only with a feature that
    /// reports statements (`tracing`).
    pub fn with_slow_statement(mut self, threshold: Duration) -> Self {
        self.slow = Slow::from(Some(threshold));

        self
    }

    /// The underlying connection. Statements sent through it directly bypass
    /// the pending-rollback check; call [`clean`](TxConnection::clean) first.
    pub fn connection(&mut self) -> &mut mysql::Conn {
        self.conn.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    /// The underlying connection.
    pub fn into_inner(self) -> mysql::Conn {
        self.conn
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs a script statement by statement (no multi-statement protocol).
    /// For DDL and fixtures; values are not bound.
    ///
    /// The script is split as the `mysql` client does: `;` inside quotes,
    /// quoted identifiers and comments stays in its statement, and
    /// `DELIMITER` lines set another terminator for routine and trigger
    /// bodies. Whatever cannot be split exactly fails with
    /// [`MySqlError::Script`] before anything is sent: an unterminated quote,
    /// a `BEGIN … END` body without `DELIMITER` lines, and a backslash right
    /// before a closing quote, since the session's `NO_BACKSLASH_ESCAPES`
    /// decides where that string ends (double the quote instead).
    pub fn script(&self, sql: &str) -> Result<(), MySqlError> {
        script(&mut *self.lock()?, sql)
    }

    /// The busy gate statements and streams share. Not part of the stable
    /// API: for tests that pin down the busy contract.
    #[doc(hidden)]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    /// From when on a statement counts as slow. Not part of the stable
    /// API: for tests that check where the threshold reaches.
    #[doc(hidden)]
    pub fn slow_statement(&self) -> Slow {
        self.slow
    }

    /// Runs `run`, which prepares and sends `statement` as `rendered`, and
    /// reports it.
    pub(crate) fn observed<T>(
        &self,
        statement: &Statement,
        rendered: &CachedSql,
        run: impl FnOnce() -> Result<T, MySqlError>,
    ) -> Result<T, MySqlError> {
        let info = StatementInfo::new(
            DialectId::MySql,
            statement,
            SqlText::from(rendered.reported()),
        );

        observe::now(info, self.slow, run)
    }

    /// The connection, for one statement; `Err(TxError::Busy)` while a
    /// streamed result is open.
    ///
    /// The statement counts itself running before its busy check and until
    /// the connection is released, so a stream that opens meanwhile waits
    /// for it before taking the lock (see `Gate`): a statement either fails
    /// at once or finishes first, and never waits for a stream.
    fn lock(&self) -> Result<Admitted<'_, MutexGuard<'_, mysql::Conn>>, MySqlError> {
        let running = self.gate.statement()?;

        Ok(running.hold(self.raw_lock()))
    }

    /// The connection's lock, for a statement that passed its busy check
    /// or a stream that waited for those.
    ///
    /// A statement that panicked leaves no state behind the lock (a
    /// transaction it was in rolls back when unwinding drops it), so a
    /// poisoned lock is still usable.
    pub(crate) fn raw_lock(&self) -> MutexGuard<'_, mysql::Conn> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the rollback a dropped transaction owes, then the lock
    /// releases, on the locked `conn`. Fails on a poisoned connection.
    pub(crate) fn clean_on(&self, conn: &mut mysql::Conn) -> Result<(), MySqlError> {
        self.rollback_owed(conn)?;
        self.locks.flush(|release| {
            self.run_on(conn, release, Expect::Exists, Report::Silent)
                .map(drop)
        })
    }

    /// Sends the rollback a dropped transaction owes, on the locked `conn`.
    /// Fails on a poisoned connection.
    fn rollback_owed(&self, conn: &mut mysql::Conn) -> Result<(), MySqlError> {
        self.locks.usable()?;

        if let Some(statement) = self.pending.statement() {
            let sql = rupa_sql::render_tx(&statement, &self.dialect)?;

            script(conn, &sql)?;
            self.pending.clear(statement);
            self.locks.after_control(&statement);
        }

        Ok(())
    }

    /// Rendered SQL is cached by statement shape; the `mysql` crate caches
    /// server-side prepared statements by SQL text (`statement_cache_size`).
    ///
    /// `exec*` prepares through the connection's statement cache. A
    /// statement whose text was made at run time (`raw().ident(..)`,
    /// `raw().sql_unchecked(..)`) is prepared for the call, run, and closed
    /// on the server, also after an error. It takes a slot of that cache
    /// while it runs ([`prepare_once`]).
    ///
    /// Dropping the iterator drains the remaining rows.
    pub(crate) fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, MySqlError> {
        let mut conn = self.lock()?;

        self.clean_on(&mut conn)?;
        let sending = self.locks.before(statement);
        let result = self.run_on(&mut conn, statement, expect, report);

        sending.after(result)
    }

    /// Runs `statement` on the locked `conn`.
    pub(crate) fn run_on(
        &self,
        conn: &mut mysql::Conn,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, MySqlError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let params = params(&rendered.params)?;
        let send = || {
            if rendered.keep.is_cached() {
                return read(conn, &*rendered.sql, params, expect);
            }

            once(conn, &rendered.sql, |conn, prepared| {
                read(conn, prepared, params, expect)
            })
        };

        match report {
            Report::Observed => self.observed(statement, &rendered, send),
            Report::Silent => send(),
        }
    }
}

/// The connection id is left out while a statement holds the connection.
impl std::fmt::Debug for MySqlExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let connection_id = self.conn.try_lock().ok().map(|conn| conn.connection_id());

        f.debug_struct("MySqlExecutor")
            .field("connection_id", &connection_id)
            .field("dirty", &self.is_dirty())
            .finish_non_exhaustive()
    }
}

impl Engine for MySqlExecutor {
    type Mode = Immediate;
}

impl Executor for MySqlExecutor {
    type Dialect = MySql;
    type Error = MySqlError;

    fn dialect(&self) -> &MySql {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, MySqlError> {
        rupa_core::sync::run_connection(self, query)
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MySqlError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch(statement, expect, Report::Observed)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        Some(self)
    }
}

impl TxConnection for MySqlExecutor {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// release that fails once the transaction ended must not report it
    /// as failed. It stays owed or poisons the connection, which stays
    /// dirty for its pool.
    fn control(&self, statement: TxStatement) -> Result<(), MySqlError> {
        let mut conn = self.lock()?;

        self.rollback_owed(&mut conn)?;

        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;

        script(&mut conn, &sql)?;
        self.locks.after_control(&statement);
        self.locks.flush_after_control(|release| {
            self.run_on(&mut conn, release, Expect::Exists, Report::Silent)
                .map(drop)
        });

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

    fn is_dirty(&self) -> bool {
        self.pending.is_pending() || self.locks.is_pending()
    }

    fn clean(&self) -> Result<(), MySqlError> {
        if !self.is_dirty() {
            return Ok(());
        }

        self.clean_on(&mut *self.lock()?)
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for MySqlExecutor {
    type Tx<'t> = MySqlTx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<MySqlTx<'_>, MySqlError> {
        Tx::begin(self, options)
    }
}
