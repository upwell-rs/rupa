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
//! [`SqlxExecutor`] is an asynchronous [`TxConnection`] and [`Transactional`]:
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
//!
//! # Streaming
//!
//! [`SqlxExecutor`] is an asynchronous `Portal`: a streamed query's
//! `execute` reads a result as
//! it is polled ([`SqlxCursor`]), holding the connection until the stream
//! is dropped, while the executor's other statements fail with
//! `TxError::Busy` without waiting; statements that passed their busy check
//! before the stream opened finish first. Batches of a `select` inside a transaction on
//! PostgreSQL come from a server-side cursor; everything else is read as
//! sqlx reads it and grouped into batches on the client.
//!
//! A model with `#[loaded]` fields streams through a server-side cursor on
//! PostgreSQL in its snapshot or a transaction. Everywhere else (MySQL,
//! SQLite, PostgreSQL with `snapshot(false)` outside a transaction) the rest
//! of the base result is read into memory before the first loads run. See
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".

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
mod portal;
#[cfg(feature = "postgres")]
pub mod postgres;
mod rows;
#[cfg(feature = "_sqlite")]
pub mod sqlite;

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::Stream;
use futures_util::lock::{Mutex, MutexGuard};
use rupa_core::asynchronous::{Executor, Transactional, Tx, TxConnection};
use rupa_core::exec::{Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{Dialect, DynPortal, RowError, SqlType, Value};
use rupa_sql::CachedSql;
use rupa_sql::cursor::{CursorIds, OpenCursor};
use sqlx::{Arguments as _, Connection as _};

#[cfg(feature = "dynamic")]
pub use driver::SqlxDriver;
pub use error::SqlxError;
#[cfg(feature = "pool")]
pub use pool::{PoolBackend, SqlxConn, SqlxManager, SqlxPool, SqlxPoolTx};
pub use portal::SqlxCursor;
use rows::SqlxRows;
/// Re-exported so applications use the same sqlx as this crate.
pub use sqlx;

type BoxDynError = Box<dyn std::error::Error + Send + Sync>;

mod sealed {
    pub trait Sealed {}

    /// Whether a prepared statement stays in the connection's statement cache.
    #[derive(Debug, Clone, Copy)]
    pub enum Keep {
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

    impl From<Keep> for bool {
        fn from(keep: Keep) -> Self {
            matches!(keep, Keep::Cached)
        }
    }
}

use sealed::Keep;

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

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`; returns the affected-row count.
    #[doc(hidden)]
    fn execute<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
    ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c;

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`, and collects up to `limit` rows.
    #[doc(hidden)]
    fn fetch<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
        limit: Option<usize>,
    ) -> impl Future<Output = Result<Vec<Self::Row>, sqlx::Error>> + Send + 'c;

    /// The rows of a prepared, cached statement, read as they are polled.
    /// The stream owns the locked connection it reads from (see
    /// `sqlx_lazy!`).
    #[doc(hidden)]
    type Lazy<'c>: Stream<Item = Result<Self::Row, sqlx::Error>> + Send + Unpin + 'c;

    /// Runs a prepared statement, kept in the statement cache when
    /// `keep` is `Keep::Cached`, on the locked `conn`, whose rows are read as the
    /// stream is polled.
    #[doc(hidden)]
    fn lazy(
        conn: MutexGuard<'_, Self::Connection>,
        sql: Arc<str>,
        args: Self::Arguments,
        keep: Keep,
    ) -> Self::Lazy<'_>;

    /// Runs a statement prepared for this run only and collects its rows:
    /// the `DECLARE` and `FETCH` of a server-side cursor, whose texts name
    /// one cursor each and would only churn the statement cache.
    #[doc(hidden)]
    fn fetch_once<'c>(
        conn: &'c mut Self::Connection,
        sql: Arc<str>,
        args: Self::Arguments,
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
            keep: $crate::Keep,
        ) -> impl Future<Output = Result<u64, sqlx::Error>> + Send + 'c {
            async move {
                let result = sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .persistent(keep.into())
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

        type Lazy<'c> = lazy::Streaming<'c>;

        fn lazy(
            conn: futures_util::lock::MutexGuard<'_, <$db as sqlx::Database>::Connection>,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            keep: $crate::Keep,
        ) -> lazy::Streaming<'_> {
            lazy::Streaming::new(self_cell::MutBorrow::new(conn), |conn| {
                sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                    .persistent(keep.into())
                    .fetch(&mut **conn.borrow_mut())
            })
        }

        fn fetch_once<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
        ) -> impl Future<Output = Result<Vec<<$db as sqlx::Database>::Row>, sqlx::Error>> + Send + 'c
        {
            sqlx::query_with(sqlx::AssertSqlSafe(sql), args)
                .persistent(false)
                .fetch_all(&mut *conn)
        }

        /// Dropping the stream discards the remaining rows.
        fn fetch<'c>(
            conn: &'c mut <$db as sqlx::Database>::Connection,
            sql: std::sync::Arc<str>,
            args: <$db as sqlx::Database>::Arguments,
            keep: $crate::Keep,
            limit: Option<usize>,
        ) -> impl Future<Output = Result<Vec<<$db as sqlx::Database>::Row>, sqlx::Error>> + Send + 'c
        {
            use futures_util::{StreamExt as _, TryStreamExt as _};
            async move {
                let query = sqlx::query_with(sqlx::AssertSqlSafe(sql), args).persistent(keep.into());
                match limit {
                    None => query.fetch_all(&mut *conn).await,
                    Some(limit) => query.fetch(&mut *conn).take(limit).try_collect().await,
                }
            }
        }
    };
}
pub(crate) use sqlx_io;

/// Defines `lazy::Streaming`, [`Backend::Lazy`] for one database: the
/// locked connection together with sqlx's row stream that borrows it, in
/// one `self_cell` (sqlx's stream borrows `&mut` the connection, and a
/// streamed result outlives the call that locked it). Dropping it drops
/// sqlx's stream, then the guard. `self_cell` takes no type parameters, so
/// it is defined per database.
macro_rules! sqlx_lazy {
    ($conn:ty, $row:ty) => {
        mod lazy {
            use std::pin::Pin;
            use std::task::{Context, Poll};

            use futures_util::lock::MutexGuard;
            use futures_util::stream::{BoxStream, Stream};
            use self_cell::{MutBorrow, self_cell};

            type Fetching<'a> = BoxStream<'a, Result<$row, sqlx::Error>>;

            self_cell!(
                /// A statement's rows, read from the locked connection as
                /// they are polled.
                pub struct Streaming<'c> {
                    owner: MutBorrow<MutexGuard<'c, $conn>>,

                    #[covariant]
                    dependent: Fetching,
                }
            );

            impl Stream for Streaming<'_> {
                type Item = Result<$row, sqlx::Error>;

                fn poll_next(
                    self: Pin<&mut Self>,
                    cx: &mut Context<'_>,
                ) -> Poll<Option<Self::Item>> {
                    self.get_mut()
                        .with_dependent_mut(|_, rows| rows.as_mut().poll_next(cx))
                }
            }
        }
    };
}
pub(crate) use sqlx_lazy;

/// A transaction (or savepoint) on a [`SqlxExecutor`]. Dropped while open, it
/// leaves the rollback to the executor (see the crate docs).
pub type SqlxTx<'t, DB> = Tx<&'t SqlxExecutor<DB>>;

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
    gate: Gate,
    cursor_ids: CursorIds,
    open_cursor: OpenCursor,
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
            gate: Gate::new(),
            cursor_ids: CursorIds::default(),
            open_cursor: OpenCursor::default(),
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
    async fn clean_on(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
        self.rollback_owed(conn).await?;
        self.close_owed(conn).await?;
        self.release_owed(conn).await
    }

    /// Sends the `CLOSE` of the open server-side cursor, if any, on the
    /// locked `conn`: after a stream's last row, or owed by a dropped one.
    async fn close_owed(&self, conn: &mut DB::Connection) -> Result<(), SqlxError> {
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

    async fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, SqlxError> {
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
    async fn run_rendered(
        &self,
        conn: &mut DB::Connection,
        rendered: CachedSql,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let args = arguments::<DB>(&rendered.params)?;
        let result = if expect == Expect::Affected {
            DB::execute(conn, rendered.sql, args, rendered.reusable.into())
                .await
                .map(Outcome::Affected)
        } else {
            DB::fetch(
                conn,
                rendered.sql,
                args,
                rendered.reusable.into(),
                expect.fetch_limit(),
            )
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
