//! The executor on one `postgres::Client`, and its transactions.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use postgres::fallible_iterator::FallibleIterator;
use postgres::types::ToSql;
use rupa_core::error::ResultError;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::observe::{Slow, SqlText, StatementInfo};
use rupa_core::prepared::Bound;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{DialectId, DynPortal, Postgres};
use rupa_driver_tokio_postgres::shared::{Param, ParamRef, PgRows, lock_timed_out};
use rupa_sql::Keep;
use rupa_sql::cursor::CursorIds;

use crate::{PgError, StatementCache};

/// A transaction (or savepoint) on a [`PgExecutor`]. Rolled back when dropped
/// without `commit`.
pub type PgTx<'t> = Tx<&'t PgExecutor>;

/// Whether a statement is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Report {
    Observed,
    /// A migration's statements are not.
    #[cfg(feature = "migrations")]
    Unobserved,
}

/// Executes queries on a `postgres::Client`, one statement at a time.
pub struct PgExecutor {
    client: Mutex<postgres::Client>,
    pub(crate) dialect: Postgres,
    pending: PendingRollback,
    locks: LockState,
    pub(crate) slot: TxSlot,
    pub(crate) gate: Gate,
    pub(crate) cursor_ids: CursorIds,
    pub(crate) statements: StatementCache,
    pub(crate) slow: Slow,
    #[cfg(feature = "migrations")]
    pub(crate) migration: rupa_migrate::protocol::postgres::State,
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
            slow: Slow::default(),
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

    /// Reports statements that run for `threshold` or longer as warnings. It
    /// has effect only with a feature that reports statements (`tracing`).
    pub fn with_slow_statement(mut self, threshold: Duration) -> Self {
        self.slow = Slow::from(Some(threshold));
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
    pub(crate) fn raw_lock(&self) -> MutexGuard<'_, postgres::Client> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The prepared statement for `sql`, from the cache or prepared now.
    ///
    /// SQL to prepare `Keep::Once` (it holds a name or text made at run time)
    /// is prepared without a lookup and not kept: dropping the statement
    /// closes it on the server.
    pub(crate) fn prepare(
        &self,
        client: &mut postgres::Client,
        sql: &Arc<str>,
        keep: Keep,
    ) -> Result<postgres::Statement, PgError> {
        if !keep.is_cached() {
            return Ok(client.prepare(sql)?);
        }

        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement);
        }

        let statement = client.prepare(sql)?;

        self.statements.insert(sql.clone(), statement.clone());

        Ok(statement)
    }

    /// Runs `send`, which prepares and sends `statement`, and reports it.
    /// `sql` is its text, if that may be reported.
    pub(crate) fn observed<T>(
        &self,
        statement: &Statement,
        sql: Option<&str>,
        send: impl FnOnce() -> Result<T, PgError>,
    ) -> Result<T, PgError> {
        let info = StatementInfo::new(DialectId::Postgres, statement, SqlText::from(sql));

        rupa_core::observe::now(info, self.slow, send)
    }

    /// Runs `send`, [`observed`](Self::observed) unless `report` says not to.
    fn reporting<T>(
        &self,
        report: Report,
        statement: &Statement,
        sql: Option<&str>,
        send: impl FnOnce() -> Result<T, PgError>,
    ) -> Result<T, PgError> {
        match report {
            Report::Observed => self.observed(statement, sql, send),
            #[cfg(feature = "migrations")]
            Report::Unobserved => send(),
        }
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    ///
    /// The statement may be stale; prepare it afresh next time.
    pub(crate) fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, PgError> {
        let mut client = self.lock()?;

        self.clean_on(&mut client)?;

        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        // A timed lock wait that ran out is an answer, not a failure: the
        // statement is fine, so it stays cached.
        let send = || {
            let prepared = self.prepare(&mut client, &rendered.sql, rendered.keep)?;

            lock_timed_out(statement, query(&mut client, &prepared, &params, expect))
        };
        let result = self.reporting(report, statement, rendered.reported(), send);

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

        let result = self.observed(bound.statement(), rendered.reported(), || {
            let prepared = self.prepare(&mut client, rendered.sql(), Keep::Cached)?;

            lock_timed_out(
                bound.statement(),
                query(&mut client, &prepared, &params, expect),
            )
        });

        if result.is_err() {
            self.statements.evict(rendered.sql());
        }

        result
    }

    /// Sends the rollback a dropped transaction owes, then the lock
    /// releases, on the locked `client`. Fails on a poisoned connection.
    pub(crate) fn clean_on(&self, client: &mut postgres::Client) -> Result<(), PgError> {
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
pub(crate) fn query<P: ToSql + Sync>(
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
            .field("slow_statement", &self.slow)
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

        self.dispatch(statement, expect, Report::Observed)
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
