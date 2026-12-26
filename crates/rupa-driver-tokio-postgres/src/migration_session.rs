//! The async migration session on [`PgExecutor`], from the shared PostgreSQL
//! protocol.

use postgres_types::ToSql;
use rupa_core::asynchronous::TxConnection;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::Report;
use rupa_core::query::Expect;
use rupa_core::{SqlType, Value};
use rupa_migrate::protocol::asynchronous::Io;
use rupa_migrate::protocol::postgres::State;

use crate::protocol::{params, values};
use crate::{PgError, PgExecutor};

rupa_migrate::__session!(async, postgres, PgExecutor);

impl Io for PgExecutor {
    type Error = PgError;
    type State = State;

    fn state(&mut self) -> &mut State {
        &mut self.migration
    }

    async fn query(
        &mut self,
        sql: &str,
        bound: &[Value],
        columns: &[SqlType],
    ) -> Result<Vec<Vec<Value>>, PgError> {
        let params = params(bound);
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
        let rows = self.client.query(sql, &refs).await?;

        values(&rows, columns)
    }

    async fn execute(&mut self, sql: &str, bound: &[Value]) -> Result<u64, PgError> {
        let params = params(bound);
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();

        Ok(self.client.execute(sql, &refs).await?)
    }

    async fn batch(&mut self, sql: &str) -> Result<(), PgError> {
        Ok(self.client.batch_execute(sql).await?)
    }

    async fn clean(&mut self) -> Result<(), PgError> {
        TxConnection::clean(self).await
    }

    async fn forget_statements(&mut self) -> Result<(), PgError> {
        self.statements.clear();

        Ok(())
    }
}

impl PgExecutor {
    /// Bounds how long a runner waits for another runner's advisory lock.
    /// Zero tries once without waiting; waits beyond PostgreSQL's
    /// `lock_timeout` maximum (about 24.8 days) are clamped to it.
    pub fn with_migration_lock_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.migration.lock_timeout = timeout;

        self
    }

    /// Bounds each statement a migration run sends once it holds the
    /// advisory lock, with PostgreSQL's `statement_timeout`: the bootstrap,
    /// journal writes and migration bodies. A statement that runs longer
    /// fails with a driver error of kind `Timeout(Statement)`, and its
    /// attempt fails like any other body failure. Set on the session, not
    /// per transaction, and restored to the connection's own value when the
    /// run releases the lock. Unset by default: no limit beyond the
    /// connection's own. Clamped to at least one millisecond and at most
    /// about 24.8 days.
    pub fn with_migration_statement_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.migration.timeouts = self.migration.timeouts.with_statement(timeout);

        self
    }

    /// Bounds each wait for a lock another session holds, once a migration
    /// run holds the advisory lock, with PostgreSQL's `lock_timeout`: an
    /// `ALTER TABLE` behind an application's long transaction, for example.
    /// The wait fails with a driver error of kind `Timeout(Lock)`. Set on
    /// the session and restored when the run releases the lock. Unset by
    /// default; clamped like
    /// [`with_migration_statement_timeout`](Self::with_migration_statement_timeout).
    /// [`with_migration_lock_timeout`](Self::with_migration_lock_timeout)
    /// bounds the wait for another runner instead.
    pub fn with_migration_lock_wait_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.migration.timeouts = self.migration.timeouts.with_lock_wait(timeout);

        self
    }

    /// Typed queries in a migration are refused by the same grammar as
    /// scripts, since Postgres has no client-side authorizer.
    pub(crate) async fn execute_migration_statement(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        self.migration.user_statement(&rendered.sql)?;

        self.dispatch(statement, expect, Report::WithoutText).await
    }
}
