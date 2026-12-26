//! Migration sessions on a PostgreSQL [`SqlxExecutor`].

use std::time::Duration;

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::Report;
use rupa_core::query::Expect;
use rupa_migrate::StateError;
use rupa_migrate::protocol::postgres::State;

use super::Engine;
use crate::{SqlxError, SqlxExecutor};

rupa_migrate::__session!(async, postgres, SqlxExecutor<sqlx::Postgres>);

/// PostgreSQL has no client-side authorizer, so typed statements are refused
/// by the same grammar as scripts.
impl Engine<sqlx::Postgres> for State {
    fn is_active(&self) -> bool {
        State::is_active(self)
    }

    fn outside_run(&self) -> Result<(), StateError> {
        State::outside_run(self)
    }

    fn lock_timeout(&mut self) -> &mut Duration {
        &mut self.lock_timeout
    }

    fn set_lock_wait_timeout(&mut self, timeout: Duration) {
        self.timeouts = self.timeouts.with_lock_wait(timeout);
    }

    async fn user_statement<'e>(
        executor: &'e mut SqlxExecutor<sqlx::Postgres>,
        statement: &'e Statement,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let rendered = rupa_sql::render_cached(statement, &executor.dialect)?;

        executor.migration.user_statement(&rendered.sql)?;

        executor
            .dispatch(statement, expect, Report::WithoutText)
            .await
    }
}

impl SqlxExecutor<sqlx::Postgres> {
    /// Bounds each statement a migration run sends once it holds the
    /// advisory lock, with PostgreSQL's `statement_timeout`: the bootstrap,
    /// journal writes and migration bodies. A statement that runs longer
    /// fails with a driver error of kind `Timeout(Statement)`, and its
    /// attempt fails like any other body failure. Set on the session, not
    /// per transaction, and restored to the connection's own value when the
    /// run releases the lock. Unset by default: no limit beyond the
    /// connection's own. Clamped to at least one millisecond and at most
    /// about 24.8 days.
    pub fn with_migration_statement_timeout(mut self, timeout: Duration) -> Self {
        self.migration.timeouts = self.migration.timeouts.with_statement(timeout);

        self
    }
}
