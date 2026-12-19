//! Synchronous RUPA executor on [`rusqlite`] (SQLite 3.38+).
//!
//! - [`SqliteExecutor`] wraps one `rusqlite::Connection`.
//! - With the `pool` feature, [`SqlitePool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `SqliteDriver` registers the driver for
//!   `sqlite:` URLs (see `rupa_core::registry`).
//!
//! # Storage formats
//!
//! SQLite has no date, UUID or JSON types; values are stored as text in
//! fixed formats, so that text order is value order:
//!
//! | value | stored as |
//! |---|---|
//! | `bool` | `INTEGER` 0/1 |
//! | `DateTime<Utc>` | `TEXT` `YYYY-MM-DDTHH:MM:SS.ffffffZ` (UTC, always 6 digits) |
//! | `NaiveDateTime` | `TEXT` `YYYY-MM-DDTHH:MM:SS.ffffff` |
//! | `NaiveDate` / `NaiveTime` | `TEXT` `YYYY-MM-DD` / `HH:MM:SS.ffffff` |
//! | `Uuid` | `TEXT`, hyphenated |
//! | JSON | `TEXT` |
//! | `Decimal<P, S>` (`decimal` feature) | `INTEGER`: the value times `10^S` (`P` at most 18) |
//!
//! A scaled integer keeps decimals exact and makes comparisons, ordering,
//! `UNIQUE` and `SUM` numeric. A decimal bound as a parameter is scaled by
//! its own scale, which a `Decimal<P, S>` always gives as `S`.
//!
//! Reading also accepts other common forms (space separator, offsets,
//! 16-byte UUID blobs).
//!
//! # Semantics
//!
//! [`SqliteExecutor::new`] enables `PRAGMA case_sensitive_like`, so `LIKE`
//! is case-sensitive as in Postgres, and `PRAGMA foreign_keys`, so
//! references are enforced (see [`SqliteExecutor::foreign_keys`]).
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - prepared statements, by SQL text, per connection (rusqlite's
//!   `prepare_cached`, an LRU of [`STATEMENT_CACHE_CAPACITY`] statements by
//!   default; see [`SqliteExecutor::set_statement_cache_size`]). A statement
//!   whose text was made at run time (`raw().ident(..)`,
//!   `raw().sql_unchecked(..)`) is prepared for its call alone and never
//!   enters it.
//!
//! # Transactions
//!
//! [`SqliteExecutor`] is a [`TxConnection`] and
//! [`Transactional`]: `begin` returns a [`SqliteTx`]; nested `begin` opens a
//! savepoint. A dropped `SqliteTx` rolls back immediately. If that fails, the
//! executor is marked dirty and the rollback is retried before the next
//! statement. Read-only transactions are refused: SQLite cannot enforce them.
//!
//! `begin` is deferred: the write lock is taken at the first write, and a
//! transaction that has read by then fails with `SQLITE_BUSY` if another
//! connection holds it, without waiting for the busy timeout. Begin a
//! transaction that reads before it writes with [`TxOptions::write`]
//! (`BEGIN IMMEDIATE`): it takes the lock at once, waiting within the busy
//! timeout.
//!
//! # Sharing
//!
//! A `rusqlite::Connection` cannot be used from two threads at once, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`SqlitePool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`SqliteExecutor`] and [`SqliteTx`] are `sync::Portal`s, read through a
//! [`SqliteCursor`]. It holds the connection's lock while it lives, and the
//! executor's other statements fail with `TxError::Busy` on any thread,
//! without waiting.
//!
//! SQLite runs in process, so a stream steps the prepared statement one row
//! at a time as the caller iterates; batches are grouped on the client, and
//! no more than one row is read ahead of the caller. Dropped early, the
//! statement is reset, which ends its read at once.
//!
//! Outside a transaction, an open stream is a read transaction of its own
//! until it ends or is dropped: in rollback-journal mode, writers on other
//! connections wait for it (within their busy timeout); in WAL mode they
//! don't.
//!
//! A model with `#[loaded]` fields steps its base statement beside the
//! statements loading its fields, one batch at a time, without reading
//! ahead.

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
mod error;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "pool")]
pub mod pool;
mod portal;
mod value;

use std::sync::{Mutex, MutexGuard, PoisonError};

use rupa_core::DynPortal;
use rupa_core::Sqlite;
use rupa_core::dialect::DialectId;
use rupa_core::error::ResultError;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::LockKey;
use rupa_core::prepared::Bound;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rusqlite::types::Value as SqlValue;

#[cfg(feature = "dynamic")]
pub use driver::SqliteDriver;
pub use error::{ForeignKeysUnchanged, SqliteError};
#[cfg(feature = "pool")]
pub use pool::{OpenMode, SqliteConn, SqliteManager, SqlitePool, SqlitePoolTx, SqliteTarget};
pub use portal::SqliteCursor;
use value::{Param, ParamRef, SqliteRows};

/// Prepared statements cached per connection.
pub const STATEMENT_CACHE_CAPACITY: usize = 128;

/// A transaction (or savepoint) on a [`SqliteExecutor`]. Rolled back when
/// dropped without `commit`.
pub type SqliteTx<'t> = Tx<&'t SqliteExecutor>;

/// Executes queries on a `rusqlite::Connection`, one statement at a time.
///
/// It streams results too (`query.execute(&tx)` on a streamed query, see [`SqliteCursor`]).
pub struct SqliteExecutor {
    conn: Mutex<rusqlite::Connection>,
    dialect: Sqlite,
    pending: PendingRollback,
    slot: TxSlot,
    gate: Gate,
    #[cfg(feature = "migrations")]
    migration: rupa_migrate::protocol::sqlite::State,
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
    fn wrap(conn: rusqlite::Connection) -> Result<Self, SqliteError> {
        conn.pragma_update(None, "case_sensitive_like", true)?;
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE_CAPACITY);

        Ok(Self {
            conn: Mutex::new(conn),
            dialect: Sqlite,
            pending: PendingRollback::default(),
            slot: TxSlot::default(),
            gate: Gate::new(),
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
    fn raw_lock(&self) -> MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqliteError> {
        let conn = self.lock()?;

        self.clean_on(&conn)?;

        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        run(
            &conn,
            &rendered.sql,
            rendered.reusable.into(),
            rendered.params.iter().map(Param),
            expect,
        )
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    fn dispatch_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, SqliteError> {
        let prepared = bound.prepared(DialectId::Sqlite, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let values = prepared.values(bound.values()).map_err(ResultError::from)?;
        let conn = self.lock()?;

        self.clean_on(&conn)?;

        run(
            &conn,
            prepared.sql(),
            Keep::Cached,
            values.map(ParamRef),
            expect,
        )
    }

    /// Sends the rollback a dropped transaction owes, on the locked `conn`.
    fn clean_on(&self, conn: &rusqlite::Connection) -> Result<(), SqliteError> {
        if let Some(statement) = self.pending.statement() {
            conn.execute_batch(&rupa_sql::render_tx(&statement, &self.dialect)?)?;
            self.pending.clear(statement);
        }

        Ok(())
    }
}

/// Whether a prepared statement stays in the statement cache.
#[derive(Debug, Clone, Copy)]
enum Keep {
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

/// Runs `sql` with `params` on `conn` and buffers what `expect` asks for.
///
/// A `Keep::Cached` statement is prepared through the statement cache. One that
/// is `Keep::Once`, because its text was made at run time, is prepared for this call
/// alone and finalized after it.
fn run<P: rusqlite::ToSql>(
    conn: &rusqlite::Connection,
    sql: &str,
    keep: Keep,
    params: impl IntoIterator<Item = P>,
    expect: Expect,
) -> Result<Outcome, SqliteError> {
    match keep {
        Keep::Cached => {
            let mut stmt = conn.prepare_cached(sql)?;

            read(&mut stmt, params, expect)
        }
        Keep::Once => {
            let mut stmt = conn.prepare(sql)?;

            read(&mut stmt, params, expect)
        }
    }
}

/// Runs the prepared `stmt` with `params` and buffers what `expect` asks for.
fn read<P: rusqlite::ToSql>(
    stmt: &mut rusqlite::Statement<'_>,
    params: impl IntoIterator<Item = P>,
    expect: Expect,
) -> Result<Outcome, SqliteError> {
    let params = rusqlite::params_from_iter(params);
    if expect == Expect::Affected {
        return Ok(Outcome::Affected(stmt.execute(params)? as u64));
    }

    let limit = expect.fetch_limit().unwrap_or(usize::MAX);
    let width = stmt.column_count();
    let mut rows = stmt.query(params)?;
    let mut out = Vec::new();
    while out.len() < limit {
        let Some(row) = rows.next()? else { break };
        out.push(
            (0..width)
                .map(|i| row.get::<_, SqlValue>(i))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }

    Ok(Outcome::Rows(Box::new(SqliteRows::new(out))))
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

        self.dispatch(statement, expect)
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
        let conn = self.lock()?;

        self.clean_on(&conn)?;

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
