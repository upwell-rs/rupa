//! Synchronous RUPA executor on the [`postgres`] crate.
//!
//! - [`PgExecutor`] wraps one `postgres::Client`.
//! - With the `pool` feature, [`PgPool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `PgDriver` registers the driver as
//!   `postgres-sync` (see `rupa_core::registry`; select it with
//!   `driver = "postgres-sync"`, since the async driver is preferred for
//!   `postgres:` URLs).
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
//! [`PgExecutor`] is a [`TxConnection`] and [`Transactional`]: `begin`
//! returns a [`PgTx`], itself an executor, and `begin` on a `PgTx` opens a
//! savepoint. A `PgTx` dropped without `commit`/`rollback` rolls back
//! immediately. If that rollback fails (e.g. the connection broke), the
//! executor is marked dirty, and the rollback is retried before the next
//! statement.
//!
//! Advisory locks (`rupa_core::lock`) are PostgreSQL's own, keyed by two
//! `int4`s. A session-lock release the server refused (inside an aborted
//! transaction) stays owed and is sent after that transaction's rollback.
//! One whose answer was lost (the connection failed) poisons the executor:
//! every later statement fails with `TxError::Poisoned`, and a pool
//! discards it.
//!
//! # Sharing
//!
//! A `postgres::Client` runs one statement at a time through `&mut`, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`PgPool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`PgExecutor`] and [`PgTx`] are `sync::Portal`s; their [`PgCursor`]
//! holds the client's lock while it lives, and the executor's other
//! statements fail with `TxError::Busy` on any thread, without waiting;
//! statements that passed their busy check before the stream opened finish
//! first.
//!
//! - **Batches inside a transaction** (`batches(n)`, `batched::<N>()` on a
//!   `select`) come from a server-side cursor: `DECLARE` once, `FETCH n`
//!   per batch, so only one batch is held at a time. The cursor is closed
//!   after the last batch, or in `Drop` when the stream is dropped earlier.
//! - **Everything else**, one-row items and anything outside a transaction,
//!   is read from the wire as it arrives and grouped into batches on the
//!   client. PostgreSQL keeps no cursor outside a transaction, and rupa
//!   never opens one (nor a `WITH HOLD` cursor) for a stream. Dropped
//!   early, the rest of the result is still sent; the client discards it
//!   before the next statement's answer.
//!
//! A model with `#[loaded]` fields streams through a server-side cursor in
//! its read-only snapshot (or the caller's transaction), one batch at a
//! time. With `snapshot(false)` outside a transaction, the rest of the base
//! result is read into memory before the first loads run: see
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".

#![warn(missing_docs)]

#[cfg(feature = "dynamic")]
mod driver;
#[cfg(feature = "migrations")]
mod migrations;
#[cfg(feature = "pool")]
pub mod pool;
mod portal;

use postgres::fallible_iterator::FallibleIterator;
use postgres::types::ToSql;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rupa_core::error::ResultError;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::prepared::Bound;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{DialectId, DynPortal, Postgres};
use rupa_driver_tokio_postgres::shared::{Param, ParamRef, PgRows, lock_timed_out};
use rupa_sql::cursor::CursorIds;

#[cfg(feature = "dynamic")]
pub use driver::PgDriver;
#[cfg(feature = "pool")]
pub use pool::{PgConn, PgManager, PgPool, PgPoolTx};
pub use portal::PgCursor;
pub use rupa_driver_tokio_postgres::{PgError, STATEMENT_CACHE_CAPACITY, StatementCache};
/// PostgreSQL schema features for migration plans: extension steps
/// ([`PgPlanExt`]) and the operator classes they provide.
#[cfg(feature = "migrations")]
pub use rupa_migrate::postgres::{
    BtreeGist, Extension, InvalidExtension, JsonbPathOps, PgPlanExt, TrgmOps,
};

/// A transaction (or savepoint) on a [`PgExecutor`]. Rolled back when dropped
/// without `commit`.
pub type PgTx<'t> = Tx<&'t PgExecutor>;

/// Executes queries on a `postgres::Client`, one statement at a time.
pub struct PgExecutor {
    client: Mutex<postgres::Client>,
    dialect: Postgres,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
    gate: Gate,
    cursor_ids: CursorIds,
    statements: StatementCache,
    #[cfg(feature = "migrations")]
    migration: rupa_migrate::protocol::postgres::State,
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

impl PgExecutor {
    /// Wraps a connected client.
    pub fn new(client: postgres::Client) -> Self {
        Self {
            client: Mutex::new(client),
            dialect: Postgres,
            pending: PendingRollback::default(),
            locks: LockState::new(DialectId::Postgres),
            slot: TxSlot::default(),
            gate: Gate::new(),
            cursor_ids: CursorIds::default(),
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
    pub fn client(&mut self) -> &mut postgres::Client {
        self.client
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The underlying client.
    pub fn into_inner(self) -> postgres::Client {
        self.client
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The prepared-statement cache, e.g. to clear it after changing the
    /// schema through [`client`](Self::client).
    pub fn statement_cache(&self) -> &StatementCache {
        &self.statements
    }

    /// The busy gate statements and streams share. Not part of the stable
    /// API: for tests that pin down the busy contract.
    #[doc(hidden)]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    /// The client, for one statement; `Err(TxError::Busy)` while a
    /// streamed result is open.
    ///
    /// The statement counts itself running before its busy check and until
    /// the client is released, so a stream that opens meanwhile waits for
    /// it before taking the lock (see `Gate`): a statement either fails at
    /// once or finishes first, and never waits for a stream.
    fn lock(&self) -> Result<Admitted<'_, MutexGuard<'_, postgres::Client>>, PgError> {
        let running = self.gate.statement()?;

        Ok(running.hold(self.raw_lock()))
    }

    /// The client's lock, for a statement that passed its busy check or a
    /// stream that waited for those.
    ///
    /// A statement that panicked leaves no state behind the lock (a
    /// transaction it was in rolls back when unwinding drops it), so a
    /// poisoned lock is still usable.
    fn raw_lock(&self) -> MutexGuard<'_, postgres::Client> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The prepared statement for `sql`, from the cache or prepared now.
    ///
    /// SQL to prepare `Keep::Once` (it holds a name or text made at run time)
    /// is prepared without a lookup and not kept: dropping the statement
    /// closes it on the server.
    fn prepare(
        &self,
        client: &mut postgres::Client,
        sql: &Arc<str>,
        keep: Keep,
    ) -> Result<postgres::Statement, PgError> {
        if matches!(keep, Keep::Once) {
            return Ok(client.prepare(sql)?);
        }

        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement);
        }

        let statement = client.prepare(sql)?;

        self.statements.insert(sql.clone(), statement.clone());

        Ok(statement)
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    ///
    /// The statement may be stale; prepare it afresh next time.
    fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, PgError> {
        let mut client = self.lock()?;

        self.clean_on(&mut client)?;

        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let prepared = self.prepare(&mut client, &rendered.sql, rendered.reusable.into())?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        // A timed lock wait that ran out is an answer, not a failure: the
        // statement is fine, so it stays cached.
        let result = lock_timed_out(statement, query(&mut client, &prepared, &params, expect));

        if result.is_err() {
            self.statements.evict(&rendered.sql);
        }

        result
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    fn dispatch_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, PgError> {
        let rendered = bound.prepared(DialectId::Postgres, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let params: Vec<ParamRef<'_>> = rendered
            .values(bound.values())
            .map_err(ResultError::from)?
            .map(ParamRef)
            .collect();
        let mut client = self.lock()?;

        self.clean_on(&mut client)?;

        let prepared = self.prepare(&mut client, rendered.sql(), Keep::Cached)?;
        let result = lock_timed_out(
            bound.statement(),
            query(&mut client, &prepared, &params, expect),
        );

        if result.is_err() {
            self.statements.evict(rendered.sql());
        }

        result
    }

    /// Sends the rollback a dropped transaction owes, then the lock
    /// releases, on the locked `client`. Fails on a poisoned connection.
    fn clean_on(&self, client: &mut postgres::Client) -> Result<(), PgError> {
        self.rollback_owed(client)?;
        self.locks.flush(|release| self.release_on(client, release))
    }

    /// Sends the rollback a dropped transaction owes, on the locked
    /// `client`. Fails on a poisoned connection.
    fn rollback_owed(&self, client: &mut postgres::Client) -> Result<(), PgError> {
        self.locks.usable()?;

        if let Some(statement) = self.pending.statement() {
            client.batch_execute(&rupa_sql::render_tx(&statement, &self.dialect)?)?;
            self.pending.clear(statement);
        }

        Ok(())
    }

    /// Sends one owed lock `release` on the locked `client`.
    fn release_on(
        &self,
        client: &mut postgres::Client,
        release: &Statement,
    ) -> Result<(), PgError> {
        let rendered = rupa_sql::render(release, &self.dialect)?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();

        client.query(&rendered.sql, &refs)?;

        Ok(())
    }
}

/// Runs a prepared `statement` with `params` on `client`.
fn query<P: ToSql + Sync>(
    client: &mut postgres::Client,
    statement: &postgres::Statement,
    params: &[P],
    expect: Expect,
) -> Result<Outcome, PgError> {
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();

    if expect == Expect::Affected {
        return Ok(Outcome::Affected(client.execute(statement, &refs)?));
    }

    let rows = match expect.fetch_limit() {
        None => client.query(statement, &refs)?,
        Some(limit) => client.query_raw(statement, refs)?.take(limit).collect()?,
    };

    Ok(Outcome::Rows(Box::new(PgRows::new(rows))))
}

/// Whether the client is closed is left out while a statement holds it.
impl std::fmt::Debug for PgExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let closed = self.client.try_lock().ok().map(|client| client.is_closed());

        f.debug_struct("PgExecutor")
            .field("closed", &closed)
            .field("dirty", &self.is_dirty())
            .field("cached_statements", &self.statements.len())
            .finish_non_exhaustive()
    }
}

impl Engine for PgExecutor {
    type Mode = Immediate;
}

impl Executor for PgExecutor {
    type Dialect = Postgres;
    type Error = PgError;

    fn dialect(&self) -> &Postgres {
        &self.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, PgError> {
        rupa_core::sync::run_connection(self, query)
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch(statement, expect)
    }

    fn execute_bound(&self, bound: Bound<'_>, expect: Expect) -> Result<Outcome, PgError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        self.dispatch_bound(bound, expect)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        Some(self)
    }
}

impl TxConnection for PgExecutor {
    /// Owed lock releases are sent after `statement`, never before it: a
    /// ROLLBACK in an aborted transaction must not wait for a release the
    /// server refuses, and a release that fails once the transaction ended
    /// must not report it as failed (it stays owed or poisons).
    fn control(&self, statement: TxStatement) -> Result<(), PgError> {
        let mut client = self.lock()?;

        self.rollback_owed(&mut client)?;

        let sql = rupa_sql::render_tx(&statement, &self.dialect)?;

        client.batch_execute(&sql)?;
        self.locks
            .flush_after_control(|release| self.release_on(&mut client, release));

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

    fn clean(&self) -> Result<(), PgError> {
        if !self.is_dirty() {
            return Ok(());
        }

        self.clean_on(&mut *self.lock()?)
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for PgExecutor {
    type Tx<'t> = PgTx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<PgTx<'_>, PgError> {
        Tx::begin(self, options)
    }
}
