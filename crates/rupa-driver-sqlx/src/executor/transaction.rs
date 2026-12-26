//! What rupa's traits ask of the executor: running queries and controlling
//! transactions.

use std::future::Future;

use rupa_core::DynPortal;
use rupa_core::asynchronous::{Executor, Transactional, Tx, TxConnection};
use rupa_core::exec::{Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::{LockKey, LockState};
use rupa_core::observe::Report;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::tx::{TxOptions, TxSlot};

use super::{SqlxExecutor, SqlxTx};
#[cfg(feature = "migrations")]
use crate::migrations;
use crate::{Backend, SqlxError};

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

        self.dispatch(statement, expect, Report::Observed).await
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
pub(super) fn lock_timed_out(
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
