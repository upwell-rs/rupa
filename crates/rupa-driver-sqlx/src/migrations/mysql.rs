use std::time::Duration;

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_migrate::StateError;
use rupa_migrate::protocol::mysql::State;

use super::Engine;
use crate::{SqlxError, SqlxExecutor};

rupa_migrate::__session!(async, mysql, SqlxExecutor<sqlx::MySql>);

/// MySQL has no client-side authorizer, so typed statements are refused
/// by the same grammar as scripts.
impl Engine<sqlx::MySql> for State {
    fn is_active(&self) -> bool {
        State::is_active(self)
    }

    fn outside_run(&self) -> Result<(), StateError> {
        State::outside_run(self)
    }

    fn lock_timeout(&mut self) -> &mut Duration {
        &mut self.lock_timeout
    }

    fn lock_wait_timeout(&mut self) -> &mut Option<Duration> {
        &mut self.timeouts.lock_wait
    }

    async fn user_statement<'e>(
        executor: &'e mut SqlxExecutor<sqlx::MySql>,
        statement: &'e Statement,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let rendered = rupa_sql::render_cached(statement, &executor.dialect)?;

        executor.migration.user_statement(&rendered.sql)?;

        executor.dispatch(statement, expect).await
    }
}

impl SqlxExecutor<sqlx::MySql> {
    /// Bounds each read-only `SELECT` a migration run sends once it holds
    /// the named lock, with MySQL's `max_execution_time`, in milliseconds
    /// from one to `u32::MAX`. MySQL has no limit for other statements:
    /// bound their lock waits with
    /// [`with_migration_lock_wait_timeout`](SqlxExecutor::with_migration_lock_wait_timeout).
    /// A `SELECT` that runs longer fails with a driver error of kind
    /// `Timeout(Statement)`. Set on the session and restored to the
    /// connection's own value when the run releases the lock. Unset by
    /// default.
    pub fn with_migration_statement_timeout(mut self, timeout: Duration) -> Self {
        self.migration.timeouts.statement = Some(timeout);

        self
    }
}
