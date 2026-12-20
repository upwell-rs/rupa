//! Synchronous RUPA executor on the [`mysql`] crate (MySQL 8.0.19+).
//!
//! - [`MySqlExecutor`] wraps one `mysql::Conn`.
//! - With the `pool` feature, [`MySqlPool`] pools them (on `r2d2`).
//! - With the `dynamic` feature, `MySqlDriver` registers the driver for
//!   `mysql:` URLs (see `rupa_core::registry`).
//!
//! For async code, prefer the sqlx-based driver (`rupa-driver-sqlx`, feature
//! `mysql`): this one blocks the calling thread for each round trip.
//!
//! # Semantics
//!
//! RUPA reproduces Postgres semantics on every backend. For MySQL that needs
//! one connection setting: `UPDATE` must report *matched* rows, not changed
//! ones (`CLIENT_FOUND_ROWS`), so that `bool`/count results of an update mean
//! the same as on Postgres. [`MySqlExecutor::connect`] and the pool set it;
//! a connection passed to [`MySqlExecutor::new`] must have been opened with
//! it ([`found_rows`] adds it to your options).
//!
//! # Transactions
//!
//! [`MySqlExecutor`] is a [`TxConnection`] and [`Transactional`]: `begin`
//! returns a [`MySqlTx`]; nested `begin` opens a savepoint; a dropped
//! `MySqlTx` rolls back immediately (or, if that fails, before the next
//! statement). Transaction-control statements that render as several
//! statements (an isolation level plus `START TRANSACTION`) are sent one by
//! one, since the driver doesn't use the multi-statement protocol.
//!
//! # Advisory locks
//!
//! Advisory locks (`rupa_core::lock`) are MySQL named locks (`GET_LOCK`),
//! which belong to the session. The executor releases a transaction-scoped
//! one (`RELEASE_LOCK`) right after its transaction commits or rolls back,
//! or the savepoint it was taken in is rolled back, so it behaves like
//! PostgreSQL's `pg_advisory_xact_lock`.
//!
//! # Sharing
//!
//! A `mysql::Conn` runs one statement at a time through `&mut`, so the
//! executor holds it behind a mutex, taken for each statement. That makes a
//! single executor, and a transaction on it, shareable by reference; prefer
//! [`MySqlPool`] when several threads query concurrently.
//!
//! # Streaming
//!
//! [`MySqlExecutor`] and [`MySqlTx`] are `sync::Portal`s, read through a
//! [`MySqlCursor`]. It holds the connection's lock while it lives, and the
//! executor's other statements fail with `TxError::Busy` on any thread,
//! without waiting; statements that passed their busy check before the
//! stream opened finish first.
//!
//! Rows are read from the wire as the caller iterates, and batches are
//! grouped on the client: MySQL's server-side cursors exist only for
//! prepared statements opened with `CURSOR_TYPE_READ_ONLY`, which the
//! `mysql` crate does not expose, so the server sends the whole result and
//! the client reads it a row at a time. A stream dropped before its last
//! row reads the rest of the result from the wire and discards it before
//! the lock is released (the protocol has no way to stop a result), so the
//! connection is clean, but the drop takes as long as reading the rest.
//!
//! A model with `#[loaded]` fields reads the rest of its base result into
//! memory before the first loads run, since MySQL answers one statement at
//! a time: memory grows with the whole base result. See
//! `rupa::core::fetch`, "Rows with `#[loaded]` fields".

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

use mysql::prelude::Queryable;
use rupa_core::exec::{Engine, Immediate, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::sync::{Executor, Transactional, Tx, TxConnection};
use rupa_core::tx::{Admitted, Gate, PendingRollback, TxOptions, TxSlot};
use rupa_core::{DialectId, DynPortal, MySql};
use rupa_sql::script::{Backslash, Grammar, Script};

#[cfg(feature = "dynamic")]
pub use driver::MySqlDriver;
pub use error::MySqlError;
#[cfg(feature = "pool")]
pub use pool::{MySqlConn, MySqlManager, MySqlPool, MySqlPoolTx};
pub use portal::MySqlCursor;
use value::{MyRows, params};

/// How [`MySqlExecutor::script`] reads a script: the session's `sql_mode`
/// may have been changed by the script or the caller, so it is not assumed.
const SCRIPT: Grammar = Grammar::MySql(Backslash::Unknown);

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

/// Executes queries on a `mysql::Conn`, one statement at a time.
///
/// It streams results too (`query.execute(&tx)` on a streamed query, see [`MySqlCursor`]).
pub struct MySqlExecutor {
    conn: Mutex<mysql::Conn>,
    dialect: MySql,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
    gate: Gate,
    #[cfg(feature = "migrations")]
    migration: rupa_migrate::protocol::mysql::State,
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
            #[cfg(feature = "migrations")]
            migration: rupa_migrate::protocol::mysql::State::default(),
        }
    }

    /// Connects with `opts` plus the settings RUPA relies on.
    pub fn connect(opts: impl Into<mysql::Opts>) -> Result<Self, MySqlError> {
        Ok(Self::new(mysql::Conn::new(found_rows(opts))?))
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
    fn raw_lock(&self) -> MutexGuard<'_, mysql::Conn> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the rollback a dropped transaction owes, then the lock
    /// releases, on the locked `conn`. Fails on a poisoned connection.
    fn clean_on(&self, conn: &mut mysql::Conn) -> Result<(), MySqlError> {
        self.rollback_owed(conn)?;
        self.locks
            .flush(|release| self.run_on(conn, release, Expect::Exists).map(drop))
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
    fn dispatch(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MySqlError> {
        let mut conn = self.lock()?;

        self.clean_on(&mut conn)?;
        let sending = self.locks.before(statement);
        let result = self.run_on(&mut conn, statement, expect);

        sending.after(result)
    }

    /// Runs `statement` on the locked `conn`.
    fn run_on(
        &self,
        conn: &mut mysql::Conn,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, MySqlError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let params = params(&rendered.params)?;

        if rendered.keep.is_cached() {
            return read(conn, &*rendered.sql, params, expect);
        }

        once(conn, &rendered.sql, |conn, prepared| {
            read(conn, prepared, params, expect)
        })
    }
}

/// Prepares `sql` for one call, whose caller closes it on the server
/// afterwards instead of leaving it in the connection's statement cache.
///
/// The `mysql` crate has no prepare that bypasses that cache: the statement
/// takes a slot of it until it is closed, so with a full cache the least
/// recently used statement is closed to make room, and prepared again when it
/// is next needed.
fn prepare_once(conn: &mut mysql::Conn, sql: &str) -> Result<mysql::Statement, mysql::Error> {
    conn.prep(sql)
}

/// Runs `body` with `sql` prepared for this call alone ([`prepare_once`]).
///
/// A failed close is ignored: `COM_STMT_CLOSE` has no reply, so the next
/// statement on the broken connection reports the failure, and reporting it
/// here would make a caller repeat a write that happened.
fn once<T>(
    conn: &mut mysql::Conn,
    sql: &str,
    body: impl FnOnce(&mut mysql::Conn, &mysql::Statement) -> Result<T, MySqlError>,
) -> Result<T, MySqlError> {
    let prepared = prepare_once(conn, sql)?;
    let result = body(conn, &prepared);
    let _ = conn.close(prepared);

    result
}

/// Runs `statement` on `conn` and buffers what `expect` asks for.
fn read<S: mysql::prelude::AsStatement>(
    conn: &mut mysql::Conn,
    statement: S,
    params: mysql::Params,
    expect: Expect,
) -> Result<Outcome, MySqlError> {
    if expect == Expect::Affected {
        conn.exec_drop(statement, params)?;
        return Ok(Outcome::Affected(conn.affected_rows()));
    }

    let limit = expect.fetch_limit().unwrap_or(usize::MAX);
    let mut rows = Vec::new();
    for row in conn.exec_iter(statement, params)? {
        if rows.len() == limit {
            break;
        }

        rows.push(row?.unwrap());
    }

    Ok(Outcome::Rows(Box::new(MyRows::new(rows))))
}

/// Runs a script on `conn`, statement by statement, once all of it split.
fn script(conn: &mut mysql::Conn, sql: &str) -> Result<(), MySqlError> {
    for statement in Script::parse(sql, SCRIPT)?.statements() {
        run_text(conn, statement)?;
    }

    Ok(())
}

/// Runs `sql` as text and reads every row of every result it returns, so an
/// error the server sends mid-result fails the call: `query_drop` drops it,
/// and a script whose `SELECT` the server interrupted (a killed query, an
/// application's `max_execution_time`) would then succeed.
pub(crate) fn run_text(conn: &mut mysql::Conn, sql: &str) -> Result<(), mysql::Error> {
    let mut result = conn.query_iter(sql)?;

    while let Some(set) = result.iter() {
        for row in set {
            row?;
        }
    }

    Ok(())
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

        self.dispatch(statement, expect)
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
            self.run_on(&mut conn, release, Expect::Exists).map(drop)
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
