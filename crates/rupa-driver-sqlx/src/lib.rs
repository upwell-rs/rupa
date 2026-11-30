//! Async RUPA executors on [`sqlx`]: Postgres, MySQL and SQLite.
//!
//! One generic executor, pool and registry driver, instantiated per
//! database by cargo feature:
//!
//! | feature | database | module | registry name | URL schemes |
//! |---|---|---|---|---|
//! | `postgres` | [`sqlx::Postgres`] | [`postgres`] | `sqlx-postgres` | `postgres`, `postgresql` |
//! | `mysql` | [`sqlx::MySql`] | [`mysql`] | `sqlx-mysql` | `mysql` |
//! | `sqlite` | [`sqlx::Sqlite`] | [`sqlite`] | `sqlx-sqlite` | `sqlite` |
//!
//! - [`SqlxExecutor`] wraps one sqlx connection (`PgConnection`,
//!   `MySqlConnection`, `SqliteConnection`).
//! - With the `pool` feature, [`SqlxPool`] pools them (on `deadpool`, like
//!   the tokio-postgres driver; see [`pool`] for why not sqlx's own pool).
//! - With the `dynamic` feature, `SqlxDriver` registers them (see
//!   `rupa_core::registry`).
//! - `tls-rustls` enables TLS on rustls, configured in the URL
//!   (`?sslmode=require`, `?ssl-mode=REQUIRED`).
//!
//! Every backend passes the shared conformance suite: results mean what they
//! mean on Postgres (MySQL `UPDATE`s report matched rows; sqlx sets
//! `CLIENT_FOUND_ROWS`), and values are stored exactly as the other rupa
//! drivers store them, so a database written by `rupa-driver-rusqlite` or
//! `rupa-driver-mysql` reads the same here.
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - prepared statements, by SQL text, per connection: sqlx's own LRU,
//!   sized by `statement_cache_size` in the database's options (sqlx's
//!   default: 100). The SQL is handed to sqlx as the render cache's
//!   `Arc<str>`, without copying.
//!
//! # Transactions
//!
//! [`SqlxExecutor`] is an [`AsyncTxConnection`] and [`AsyncTransactional`]:
//! `begin` returns a [`SqlxTx`], and `begin` on that opens a savepoint. Transaction
//! control is rendered by rupa (isolation levels, read-only, savepoints) and
//! sent as plain SQL; sqlx's own `Transaction` type is not involved. A
//! `SqlxTx` dropped while open marks the executor dirty, and the rollback is
//! sent before the connection's next statement; [`SqlxPool`] closes a
//! connection returned with its transaction still open (see [`pool`]).
//!
//! On SQLite, `begin` is deferred: a transaction that reads before it writes
//! can fail its first write with `SQLITE_BUSY`, without waiting, when another
//! connection writes at the same time. Begin it with
//! [`TxOptions::write`](rupa_core::tx::TxOptions::write) (`BEGIN IMMEDIATE`)
//! to take the write lock at once, waiting within the busy timeout.
//!
//! Advisory locks (`rupa_core::lock`) work on PostgreSQL and MySQL as in
//! their native drivers: the MySQL executor releases a transaction-scoped
//! named lock when its transaction ends. SQLite refuses them with
//! `TxError::Unsupported`. A dropped session lock guard is released before
//! the next statement, after any owed rollback.

#![warn(missing_docs)]
// With no database feature there is nothing to instantiate the glue for.
#![cfg_attr(
    not(any(feature = "postgres", feature = "mysql", feature = "_sqlite")),
    allow(unused)
)]

#[cfg(feature = "dynamic")]
mod driver;
mod error;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "mysql")]
pub mod mysql;
#[cfg(feature = "pool")]
pub mod pool;
#[cfg(feature = "postgres")]
pub mod postgres;
mod rows;
#[cfg(feature = "_sqlite")]
pub mod sqlite;

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::lock::{Mutex, MutexGuard};
use rupa_core::exec::{AsyncExecutor, Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::query::Expect;
use rupa_core::tx::{
    AsyncTransactional, AsyncTx, AsyncTxConnection, PendingRollback, TxOptions, TxSlot,
};
use rupa_core::{Dialect, RowError, SqlType, Value};
use sqlx::{Arguments as _, Connection as _};

#[cfg(feature = "dynamic")]
pub use driver::SqlxDriver;
pub use error::SqlxError;
#[cfg(feature = "pool")]
pub use pool::{PoolBackend, SqlxConn, SqlxManager, SqlxPool, SqlxPoolTx};
use rows::SqlxRows;
/// Re-exported so applications use the same sqlx as this crate.
pub use sqlx;

type BoxDynError = Box<dyn std::error::Error + Send + Sync>;

mod sealed {
    pub trait Sealed {}
}

/// A sqlx database rupa can drive: [`sqlx::Postgres`], [`sqlx::MySql`] or
/// [`sqlx::Sqlite`], each behind its cargo feature.
///
/// The glue between rupa and sqlx for one database: its dialect, how
/// [`Value`]s are bound and read, and the few calls whose types differ per
/// database. Sealed; the methods are implementation details.
pub trait Backend: sqlx::Database + sqlx::database::HasStatementCache + sealed::Sealed {
    /// The rupa dialect statements are rendered in.
    type Dialect: Dialect + Copy + Default + Send + Sync + 'static;

    /// The engine's migration session state.
    #[cfg(feature = "migrations")]
    #[doc(hidden)]
    type Migration: migrations::Engine<Self>;

    /// The registry name of this database's [`SqlxDriver`].
    const DRIVER: &'static str;

    /// URL schemes this database's [`SqlxDriver`] accepts.
    const SCHEMES: &'static [&'static str];

    /// Appends `value` to `args`.
    #[doc(hidden)]
    fn bind(args: &mut Self::Arguments, value: &Value) -> Result<(), BoxDynError>;

    /// Reads column `index` of `row` (in range) as `want`.
    #[doc(hidden)]
    fn read(row: &Self::Row, index: usize, want: SqlType) -> Result<Value, RowError>;

    /// Runs a prepared, cached statement; returns the affected-row count.
    #[doc(hidden)]
    fn execute<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
    ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c;

    /// Runs a prepared, cached statement and collects up to `limit` rows.
    #[doc(hidden)]
    fn fetch<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
        limit: Option<usize>,
    ) -> impl Future<Output = Result<Vec<Self::Row>, sqlx::Error>> + Send + 'c;

    /// Runs `;`-separated SQL without parameters or preparing (transaction
    /// control, DDL). A script that must be split is split whole first.
    #[doc(hidden)]
    fn script<'c>(
        conn: &'c mut Self::Connection,
        sql: &'c str,
    ) -> impl Future<Output = Result<(), SqlxError>> + Send + 'c;

    /// Sends `sql` as one simple query, unsplit.
    #[cfg(feature = "migrations")]
    #[doc(hidden)]
    fn raw<'c>(
        conn: &'c mut Self::Connection,
        sql: &'c str,
    ) -> impl Future<Output = Result<(), sqlx::Error>> + Send + 'c;
}

/// Implements [`Backend`]'s I/O methods for one database; they are the same
/// code, but sqlx's executor bounds are only nameable per database.
macro_rules! sqlx_io {
    ($db:ty) => {
        /// rupa SQL is generated with every value bound, never spliced.
        fn execute<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
        ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c {
            async move {
                let result = sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .execute(&mut *conn)
                    .await?;
                Ok(result.rows_affected())
            }
        }

        #[cfg(feature = "migrations")]
        fn raw<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: &'c str,
        ) -> impl Future<Output = Result<(), sqlx::Error>> + Send + 'c {
            async move {
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                    .execute(&mut *conn)
                    .await
                    .map(drop)
            }
        }

        /// Dropping the stream discards the remaining rows.
        fn fetch<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            limit: Option<usize>,
        ) -> impl Future<Output = Result<Vec<<$db as sqlx::Database>::Row>, sqlx::Error>> + Send + 'c
        {
            use futures_util::{StreamExt as _, TryStreamExt as _};
            async move {
                let query = sqlx::query_with(sqlx::AssertSqlSafe(sql), args);
                match limit {
                    None => query.fetch_all(&mut *conn).await,
                    Some(limit) => query.fetch(&mut *conn).take(limit).try_collect().await,
                }
            }
        }
    };
}
pub(crate) use sqlx_io;

/// A transaction (or savepoint) on a [`SqlxExecutor`]. Dropped while open, it
/// leaves the rollback to the executor (see the crate docs).
pub type SqlxTx<'t, DB> = AsyncTx<&'t SqlxExecutor<DB>>;

/// Executes queries on one sqlx connection.
///
/// sqlx runs a statement through `&mut` on its connection, so the executor
/// holds it behind an async lock, taken for each statement. That makes a
/// single executor, and a transaction on it, shareable by reference across
/// tasks; prefer [`SqlxPool`] when tasks query concurrently.
pub struct SqlxExecutor<DB: Backend> {
    conn: Mutex<DB::Connection>,
    dialect: DB::Dialect,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
    broken: AtomicBool,
    #[cfg(feature = "migrations")]
    migration: DB::Migration,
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
    /// the pending-rollback check; call [`clean`](AsyncTxConnection::clean)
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
        let mut conn = self.lock().await;

        self.clean_on(&mut conn).await?;

        let result = DB::script(&mut conn, sql).await;

        result.map_err(|e| self.failed(e))
    }

    /// The connection, for one statement.
    async fn lock(&self) -> MutexGuard<'_, DB::Connection> {
        self.conn.lock().await
    }

    /// Sends the rollback a dropped transaction owes, then the lock
    /// releases, on the locked `conn`. Fails on a poisoned connection; a
    /// release that fails, or whose future is cancelled, poisons it.
    async fn clean_on(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        self.rollback_owed(conn).await?;
        self.release_owed(conn).await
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
            Ok(()) => owed.sent(),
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

    async fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqlxError> {
        let mut conn = self.lock().await;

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
        let args = arguments::<DB>(&rendered.params)?;
        let result = if expect == Expect::Affected {
            DB::execute(conn, rendered.sql, args)
                .await
                .map(Outcome::Affected)
        } else {
            DB::fetch(conn, rendered.sql, args, expect.fetch_limit())
                .await
                .map(|rows| Outcome::Rows(Box::new(SqlxRows::<DB>::new(rows))))
        };

        result.map_err(|e| self.failed(e))
    }

    fn failed(&self, e: impl Into<SqlxError>) -> SqlxError {
        let e = e.into();

        if e.is_fatal() {
            self.broken.store(true, Ordering::Release);
        }

        e
    }
}

/// `values` bound in order.
fn arguments<DB: Backend>(values: &[Value]) -> Result<DB::Arguments, SqlxError> {
    let mut args = DB::Arguments::default();

    args.reserve(values.len(), 0);

    for value in values {
        DB::bind(&mut args, value).map_err(sqlx::Error::Encode)?;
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
    type Completion = Awaited;
}

impl<DB: Backend> AsyncExecutor for SqlxExecutor<DB> {
    type Dialect = DB::Dialect;
    type Error = SqlxError;

    fn dialect(&self) -> &DB::Dialect {
        &self.dialect
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqlxError> {
        #[cfg(feature = "migrations")]
        migrations::Engine::outside_run(&self.migration)?;

        self.dispatch(statement, expect).await
    }
}

impl<DB: Backend> AsyncTxConnection for SqlxExecutor<DB> {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// release that fails once the transaction ended must not report it
    /// as failed. It stays owed or poisons the connection, which stays
    /// dirty for its pool.
    async fn control(&self, statement: TxStatement) -> Result<(), SqlxError> {
        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;
        let mut conn = self.lock().await;

        self.rollback_owed(&mut conn).await?;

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

    fn is_dirty(&self) -> bool {
        self.pending.is_pending() || self.locks.is_pending()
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

        self.clean_on(&mut *self.lock().await).await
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

impl<DB: Backend> AsyncTransactional for SqlxExecutor<DB> {
    type Tx<'t> = SqlxTx<'t, DB>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<SqlxTx<'_, DB>, SqlxError>> + Send {
        AsyncTx::begin(self, options)
    }
}
