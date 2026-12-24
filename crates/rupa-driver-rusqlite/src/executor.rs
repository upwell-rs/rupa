//! The executor on one `rusqlite::Connection`, and its transactions.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rupa_core::DynPortal;
use rupa_core::Sqlite;
use rupa_core::dialect::DialectId;
use rupa_core::error::ResultError;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::LockKey;
use rupa_core::observe::{Slow, SqlText, StatementInfo, now};
use rupa_core::prepared::Bound;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_sql::{CachedSql, Keep};

use crate::statement::{run, run_rendered};
use crate::value::ParamRef;
use crate::{ForeignKeysUnchanged, SqliteError};

#[cfg(test)]
mod tests;

/// Prepared statements cached per connection.
pub const STATEMENT_CACHE_CAPACITY: usize = 128;

/// A transaction (or savepoint) on a [`SqliteExecutor`]. Rolled back when
/// dropped without `commit`.
pub type SqliteTx<'t> = Tx<&'t SqliteExecutor>;

/// Executes queries on a `rusqlite::Connection`, one statement at a time.
///
/// It streams results too (`query.execute(&tx)` on a streamed query, see [`SqliteCursor`](crate::SqliteCursor)).
pub struct SqliteExecutor {
    conn: Mutex<rusqlite::Connection>,
    pub(crate) dialect: Sqlite,
    pending: PendingRollback,
    slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) slow: Slow,
    #[cfg(feature = "migrations")]
    pub(crate) migration: rupa_migrate::protocol::sqlite::State,
}

impl SqliteExecutor {
    /// Wraps a connection, enabling foreign keys and Postgres-compatible
    /// `LIKE` semantics.
    ///
    /// # Errors
    ///
    /// [`SqliteError::ForeignKeys`] when the connection has a transaction
    /// open and does not already enforce foreign keys. The connection is
    /// closed then, which rolls that transaction back.
    pub fn new(conn: rusqlite::Connection) -> Result<Self, SqliteError> {
        Self::wrap(conn)?.foreign_keys(true)
    }

    /// Wraps a connection, leaving its `foreign_keys` setting as it is.
    pub(crate) fn wrap(conn: rusqlite::Connection) -> Result<Self, SqliteError> {
        conn.pragma_update(None, "case_sensitive_like", true)?;
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE_CAPACITY);

        Ok(Self {
            conn: Mutex::new(conn),
            dialect: Sqlite,
            pending: PendingRollback::default(),
            slot: TxSlot::default(),
            gate: Gate::new(),
            slow: Slow::default(),
            #[cfg(feature = "migrations")]
            migration: rupa_migrate::protocol::sqlite::State::default(),
        })
    }

    /// Keeps at most `capacity` prepared statements (`0`: prepare every
    /// query anew).
    pub fn set_statement_cache_size(&mut self, capacity: usize) {
        self.connection()
            .set_prepared_statement_cache_capacity(capacity);
    }

    /// Reports a statement that runs for `threshold` or longer as slow. It
    /// has effect only with a feature that reports statements (`tracing`).
    /// A pool sets it from
    /// [`PoolConfig::slow_statement`](rupa_core::config::PoolConfig::slow_statement).
    pub fn with_slow_statement(mut self, threshold: Duration) -> Self {
        self.slow = Slow::from(Some(threshold));

        self
    }

    /// Turns foreign key enforcement on or off, so references are enforced as
    /// in Postgres. It is on by default, as with `SqliteManager::foreign_keys`.
    ///
    /// # Errors
    ///
    /// [`SqliteError::ForeignKeys`] when the setting differs afterwards,
    /// because SQLite ignores the change while a transaction is open on the
    /// connection. The connection is closed then, which rolls that
    /// transaction back.
    pub fn foreign_keys(mut self, on: bool) -> Result<Self, SqliteError> {
        self.clean()?;

        let conn = self.connection();

        conn.pragma_update(None, "foreign_keys", on)?;

        let now: bool = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;

        if now != on {
            return Err(SqliteError::ForeignKeys(ForeignKeysUnchanged));
        }

        Ok(self)
    }

    /// Opens a private in-memory database.
    pub fn open_in_memory() -> Result<Self, SqliteError> {
        Self::new(rusqlite::Connection::open_in_memory()?)
    }

    /// Opens (or creates) the database file at `path`.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, SqliteError> {
        Self::new(rusqlite::Connection::open(path)?)
    }

    /// The underlying connection. Statements sent through it directly bypass
    /// the pending-rollback check; call [`clean`](TxConnection::clean) first.
    pub fn connection(&mut self) -> &mut rusqlite::Connection {
        self.conn.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    /// The underlying connection.
    pub fn into_inner(self) -> rusqlite::Connection {
        self.conn
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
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
    /// the connection is released, so a stream that opens meanwhile waits
    /// for it before taking the lock (see `Gate`): a statement either fails
    /// at once or finishes first, and never waits for a stream.
    fn lock(&self) -> Result<Admitted<'_, MutexGuard<'_, rusqlite::Connection>>, SqliteError> {
        let running = self.gate.statement()?;

        Ok(running.hold(self.raw_lock()))
    }

    /// The connection's lock, for a statement that passed its busy check
    /// or a stream that waited for those.
    ///
    /// A statement that panicked leaves no state behind the lock (a
    /// transaction it was in rolls back when unwinding drops it), so a
    /// poisoned lock is still usable.
    pub(crate) fn raw_lock(&self) -> MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The connection for one statement: past the busy check, with any owed
    /// rollback sent.
    fn ready(&self) -> Result<Admitted<'_, MutexGuard<'_, rusqlite::Connection>>, SqliteError> {
        let conn = self.lock()?;

        self.clean_on(&conn)?;

        Ok(conn)
    }

    /// Runs `send`, which prepares and runs `statement` as `sql`, and reports
    /// it.
    pub(crate) fn observed<T>(
        &self,
        statement: &Statement,
        sql: SqlText<'_>,
        send: impl FnOnce() -> Result<T, SqliteError>,
    ) -> Result<T, SqliteError> {
        now(
            StatementInfo::new(DialectId::Sqlite, statement, sql),
            self.slow,
            send,
        )
    }

    /// Renders `statement` and hands it to `send` with the ready connection.
    ///
    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    pub(crate) fn dispatch(
        &self,
        statement: &Statement,
        send: impl FnOnce(&rusqlite::Connection, &CachedSql) -> Result<Outcome, SqliteError>,
    ) -> Result<Outcome, SqliteError> {
        let conn = self.ready()?;
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        send(&conn, &rendered)
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    fn dispatch_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, SqliteError> {
        let prepared = bound.prepared(DialectId::Sqlite, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let values = prepared.values(bound.values()).map_err(ResultError::from)?;
        let conn = self.ready()?;

        self.observed(
            bound.statement(),
            SqlText::from(prepared.reported()),
            || {
                run(
                    &conn,
                    prepared.sql(),
                    Keep::Cached,
                    values.map(ParamRef),
                    expect,
                )
            },
        )
    }

    /// Sends the rollback a dropped transaction owes, on the locked `conn`.
    pub(crate) fn clean_on(&self, conn: &rusqlite::Connection) -> Result<(), SqliteError> {
        if let Some(statement) = self.pending.statement() {
            conn.execute_batch(&rupa_sql::render_tx(&statement, &self.dialect)?)?;
            self.pending.clear(statement);
        }

        Ok(())
    }
}

/// The path is left out while a statement holds the connection.
impl std::fmt::Debug for SqliteExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let path = self
            .conn
            .try_lock()
            .ok()
            .map(|conn| conn.path().map(String::from));

        f.debug_struct("SqliteExecutor")
            .field("path", &path.flatten())
            .field("dirty", &self.pending.is_pending())
            .finish_non_exhaustive()
    }
}

impl Engine for SqliteExecutor {
    type Mode = Immediate;
}

impl Executor for SqliteExecutor {
    type Dialect = Sqlite;
    type Error = SqliteError;

    fn dialect(&self) -> &Sqlite {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, SqliteError> {
        rupa_core::sync::run_connection(self, query)
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqliteError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch(statement, |conn, rendered| {
            self.observed(statement, SqlText::from(rendered.reported()), || {
                run_rendered(conn, rendered, expect)
            })
        })
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, SqliteError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch_bound(bound, expect)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        Some(self)
    }
}

impl TxConnection for SqliteExecutor {
    fn control(&self, statement: TxStatement) -> Result<(), SqliteError> {
        let conn = self.ready()?;
        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;

        Ok(conn.execute_batch(&sql)?)
    }

    fn defer_rollback(&self, depth: u32) {
        self.pending.defer(depth);
    }

    /// SQLite has no advisory locks (`rupa_core::lock` refuses them before
    /// any statement), so no guard ever holds one.
    fn defer_unlock(&self, _key: LockKey) {}

    /// SQLite takes no advisory locks, so nothing poisons a connection.
    fn poison(&self) {}

    fn is_dirty(&self) -> bool {
        self.pending.is_pending()
    }

    fn clean(&self) -> Result<(), SqliteError> {
        if !self.pending.is_pending() {
            return Ok(());
        }

        self.clean_on(&*self.lock()?)
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for SqliteExecutor {
    type Tx<'t> = SqliteTx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<SqliteTx<'_>, SqliteError> {
        Tx::begin(self, options)
    }
}
