//! Async RUPA executor on [`tokio_postgres`].
//!
//! - [`PgExecutor`] wraps one `tokio_postgres::Client`.
//! - With the `pool` feature, `PgPool` pools them (on `deadpool`).
//! - With the `dynamic` feature, `PgDriver` registers the driver for
//!   `postgres:` URLs (see `rupa_core::registry`).
//! - With `tls-rustls`, `PgPool::connect` negotiates TLS on rustls as the
//!   URL's `sslmode` asks.
//!
//! # Performance
//!
//! Two caches, so a repeated query neither renders nor parses again:
//!
//! - rendered SQL, by statement shape, process-wide (`rupa_sql::cache`);
//! - server-side prepared statements, by SQL text, per connection
//!   ([`StatementCache`], [`STATEMENT_CACHE_CAPACITY`] by default; see
//!   [`PgExecutor::with_statement_cache_size`]). A cached query costs one
//!   round trip instead of two.
//!
//! # Transactions
//!
//! [`PgExecutor`] is an [`AsyncTxConnection`] and [`AsyncTransactional`]:
//! `begin` returns a [`PgTx`], itself an executor, and `begin` on a `PgTx` opens a savepoint.
//! Rust has no async `Drop`, so a `PgTx` dropped without `commit`/`rollback`
//! cannot roll back on the spot. Instead it marks the executor dirty, and the
//! rollback is sent before the connection's next statement; `PgPool` closes a
//! connection returned with its transaction still open, so its locks end
//! with the session.
//!
//! Advisory locks (`rupa_core::lock`) are PostgreSQL's own, keyed by two
//! `int4`s. A dropped async session lock guard is released the same way as
//! a dropped transaction is rolled back: before the next statement, after
//! any owed rollback.

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
#[cfg(feature = "migrations")]
mod migration_session;
#[cfg(feature = "pool")]
pub mod pool;
#[cfg(feature = "migration-protocol")]
#[doc(hidden)]
pub mod protocol;
#[doc(hidden)]
pub mod shared;

use futures_util::lock::Mutex;
use futures_util::{StreamExt, TryStreamExt, pin_mut};
use postgres_types::ToSql;
use std::future::Future;
use std::sync::Arc;

use rupa_core::exec::{AsyncExecutor, Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::query::Expect;
use rupa_core::tx::{
    AsyncTransactional, AsyncTx, AsyncTxConnection, PendingRollback, TxOptions, TxSlot,
};
use rupa_core::{DialectId, Postgres};

#[cfg(feature = "dynamic")]
pub use driver::PgDriver;
#[cfg(feature = "pool")]
pub use pool::{PgConn, PgManager, PgPool, PgPoolTx};
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};
use shared::{Param, PgRows, lock_timed_out};
pub use shared::{PgError, STATEMENT_CACHE_CAPACITY, StatementCache};

/// A transaction (or savepoint) on a [`PgExecutor`]. Dropped while open, it
/// leaves the rollback to the executor (see the crate docs).
pub type PgTx<'t> = AsyncTx<&'t PgExecutor>;

/// Executes queries on a `tokio_postgres::Client`. The client pipelines
/// concurrent statements itself, so the executor, and a transaction on it,
/// is shared by reference without a lock; only an owed rollback is sent
/// under one, so concurrent statements send it once.
pub struct PgExecutor {
    client: tokio_postgres::Client,
    dialect: Postgres,
    pending: PendingRollback,
    rolling_back: Mutex<()>,
    locks: LockState,
    slot: TxSlot,
    statements: StatementCache,
    #[cfg(feature = "migrations")]
    migration: rupa_migrate::protocol::postgres::State,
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
    /// pending-rollback check; call [`clean`](AsyncTxConnection::clean) first.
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
    async fn prepare(&self, sql: &Arc<str>) -> Result<tokio_postgres::Statement, PgError> {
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
    async fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, PgError> {
        self.clean().await?;
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let prepared = self.prepare(&rendered.sql).await?;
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

    async fn query(
        &self,
        statement: &tokio_postgres::Statement,
        params: &[Param<'_>],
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
    /// Sends the rollback a dropped transaction owes. Fails on a poisoned
    /// connection.
    ///
    /// Statements share the executor across tasks, so the rollback is sent
    /// under `rolling_back` and stays owed until answered: a concurrent
    /// caller waits for it rather than sending it again, which would name
    /// the savepoint it released and abort the transaction around it. One
    /// cancelled in flight poisons the connection.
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
            Ok(()) => owed.sent(),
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
    type Completion = Awaited;
}

impl AsyncExecutor for PgExecutor {
    type Dialect = Postgres;
    type Error = PgError;

    fn dialect(&self) -> &Postgres {
        &self.dialect
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch(statement, expect).await
    }
}

impl AsyncTxConnection for PgExecutor {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// ROLLBACK in an aborted transaction must not wait for a release the
    /// server refuses, and a release that fails once the transaction ended
    /// must not report it as failed (it stays owed or poisons).
    async fn control(&self, statement: TxStatement) -> Result<(), PgError> {
        self.rollback_owed().await?;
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
        self.rollback_owed().await?;
        self.release_owed().await
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl AsyncTransactional for PgExecutor {
    type Tx<'t> = PgTx<'t>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<PgTx<'_>, PgError>> + Send {
        AsyncTx::begin(self, options)
    }
}
