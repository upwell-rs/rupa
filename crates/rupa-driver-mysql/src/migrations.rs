//! The sync migration session on [`MySqlExecutor`], from the shared MySQL
//! protocol.

use std::time::Duration;

use mysql::prelude::Queryable;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::tx::TxConnection;
use rupa_core::{SqlType, Value};
use rupa_migrate::StateError;
use rupa_migrate::protocol::SqlState;
use rupa_migrate::protocol::mysql::State;
use rupa_migrate::protocol::sync::Io;

use crate::value::{from_mysql, to_mysql};
use crate::{MySqlError, MySqlExecutor};

rupa_migrate::__session!(sync, mysql, MySqlExecutor);

impl From<StateError> for MySqlError {
    fn from(state: StateError) -> Self {
        Self::Migration(state)
    }
}

impl SqlState for MySqlError {
    fn sqlstate(&self) -> Option<String> {
        match self {
            Self::Db(mysql::Error::MySqlError(error)) => Some(error.state.clone()),
            _ => None,
        }
    }
}

/// `values` as positional parameters.
fn params(values: &[Value]) -> Result<mysql::Params, MySqlError> {
    if values.is_empty() {
        return Ok(mysql::Params::Empty);
    }

    let positional = values.iter().map(to_mysql).collect::<Result<_, _>>()?;

    Ok(mysql::Params::Positional(positional))
}

impl Io for MySqlExecutor {
    type Error = MySqlError;
    type State = State;

    fn state(&mut self) -> &mut State {
        &mut self.migration
    }

    fn query(
        &mut self,
        sql: &str,
        bound: &[Value],
        columns: &[SqlType],
    ) -> Result<Vec<Vec<Value>>, MySqlError> {
        let rows: Vec<mysql::Row> = self.connection().exec(sql, params(bound)?)?;

        rows.into_iter()
            .map(|row| {
                let values = row.unwrap();

                columns
                    .iter()
                    .zip(&values)
                    .map(|(want, value)| {
                        from_mysql(value, *want).map_err(|e| MySqlError::Result(e.into()))
                    })
                    .collect()
            })
            .collect()
    }

    fn execute(&mut self, sql: &str, bound: &[Value]) -> Result<u64, MySqlError> {
        self.connection().exec_drop(sql, params(bound)?)?;

        Ok(self.connection().affected_rows())
    }

    fn batch(&mut self, sql: &str) -> Result<(), MySqlError> {
        Ok(crate::run_text(self.connection(), sql)?)
    }

    fn clean(&mut self) -> Result<(), MySqlError> {
        TxConnection::clean(self)
    }
}

impl MySqlExecutor {
    /// Bounds how long a runner waits for another runner's named lock, in
    /// whole seconds rounded up; zero tries once without waiting.
    pub fn with_migration_lock_timeout(mut self, timeout: Duration) -> Self {
        self.migration.lock_timeout = timeout;

        self
    }

    /// Bounds each read-only `SELECT` a migration run sends once it holds
    /// the named lock, with MySQL's `max_execution_time`, in milliseconds
    /// from one to `u32::MAX`. MySQL has no limit for other statements:
    /// bound their lock waits with
    /// [`with_migration_lock_wait_timeout`](Self::with_migration_lock_wait_timeout).
    /// A `SELECT` that runs longer fails with a driver error of kind
    /// `Timeout(Statement)`. Set on the session and restored to the
    /// connection's own value when the run releases the lock. Unset by
    /// default.
    pub fn with_migration_statement_timeout(mut self, timeout: Duration) -> Self {
        self.migration.timeouts.statement = Some(timeout);

        self
    }

    /// Bounds each wait for a lock another session holds, once a migration
    /// run holds the named lock: metadata locks, which DDL waits for, with
    /// `lock_wait_timeout`, and InnoDB row locks with
    /// `innodb_lock_wait_timeout`, both in whole seconds rounded up, from
    /// one second to a year. The wait fails with a driver error of kind
    /// `Timeout(Lock)` (MySQL error 1205). Set on the session and restored
    /// when the run releases the lock. Unset by default.
    /// [`with_migration_lock_timeout`](Self::with_migration_lock_timeout)
    /// bounds the wait for another runner instead.
    pub fn with_migration_lock_wait_timeout(mut self, timeout: Duration) -> Self {
        self.migration.timeouts.lock_wait = Some(timeout);

        self
    }

    /// Typed queries in a migration are refused by the same grammar as
    /// scripts, since MySQL has no client-side authorizer.
    pub(super) fn execute_migration_statement(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, MySqlError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        self.migration.user_statement(&rendered.sql)?;

        self.dispatch(statement, expect)
    }
}
