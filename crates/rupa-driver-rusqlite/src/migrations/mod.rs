//! The sync migration session on [`SqliteExecutor`], from the shared SQLite
//! protocol.

mod authorization;

use std::time::Duration;

use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::sync::TxConnection;
use rupa_core::{SqlType, Value};
use rupa_migrate::StateError;
use rupa_migrate::protocol::SqlState;
use rupa_migrate::protocol::sqlite::{self, State};
use rupa_migrate::protocol::sync::{Io, SqliteIo};

use crate::statement::run_rendered;
use crate::value::{Param, from_sql};
use crate::{SqliteError, SqliteExecutor};

rupa_migrate::__session!(sync, sqlite, SqliteExecutor);

impl From<StateError> for SqliteError {
    fn from(state: StateError) -> Self {
        Self::Migration(state)
    }
}

/// SQLite reports result codes, not SQLSTATEs: this is the extended result
/// code in decimal, as sqlx reports it, which the SQLite engine reads to tell
/// a held writer lock from other failures.
impl SqlState for SqliteError {
    fn sqlstate(&self) -> Option<String> {
        match self {
            Self::Db(rusqlite::Error::SqliteFailure(error, _)) => {
                Some(error.extended_code.to_string())
            }
            _ => None,
        }
    }
}

impl Io for SqliteExecutor {
    type Error = SqliteError;
    type State = State;

    fn state(&mut self) -> &mut State {
        &mut self.migration
    }

    fn query(
        &mut self,
        sql: &str,
        bound: &[Value],
        columns: &[SqlType],
    ) -> Result<Vec<Vec<Value>>, SqliteError> {
        let mut statement = self.connection().prepare(sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(bound.iter().map(Param)))?;
        let mut out = Vec::new();

        while let Some(row) = rows.next()? {
            let values = columns
                .iter()
                .enumerate()
                .map(|(index, want)| {
                    let value = row.get_ref(index)?;

                    from_sql(value, *want, index).map_err(|e| SqliteError::Result(e.into()))
                })
                .collect::<Result<_, _>>()?;

            out.push(values);
        }

        Ok(out)
    }

    fn execute(&mut self, sql: &str, bound: &[Value]) -> Result<u64, SqliteError> {
        let count = self
            .connection()
            .execute(sql, rusqlite::params_from_iter(bound.iter().map(Param)))?;

        Ok(count as u64)
    }

    fn batch(&mut self, sql: &str) -> Result<(), SqliteError> {
        Ok(self.connection().execute_batch(sql)?)
    }

    fn clean(&mut self) -> Result<(), SqliteError> {
        TxConnection::clean(self)
    }
}

impl SqliteIo for SqliteExecutor {
    fn is_autocommit(&mut self) -> Result<bool, SqliteError> {
        Ok(self.connection().is_autocommit())
    }

    fn authorizer(&mut self, enabled: bool) -> Result<(), SqliteError> {
        authorization::install(self.connection(), enabled)
    }
}

impl SqliteExecutor {
    /// Bounds migration writer-lock acquisition. An existing durable owner fails immediately.
    pub fn with_migration_lock_timeout(mut self, timeout: Duration) -> Self {
        self.migration.lock_timeout = timeout;

        self
    }

    /// Bounds each wait for SQLite's writer lock once a migration run owns
    /// the target, with `busy_timeout`: each attempt's `BEGIN IMMEDIATE` and
    /// journal write behind an application's write transaction. The wait
    /// fails with [`Error::Busy`](rupa_migrate::Error::Busy) or a driver
    /// error of kind `Timeout(Lock)`. Restored with the connection's own
    /// `busy_timeout` when the run releases the target. Unset by default:
    /// the run keeps waiting up to
    /// [`with_migration_lock_timeout`](Self::with_migration_lock_timeout),
    /// which bounds the first acquisition. SQLite has no statement timeout.
    pub fn with_migration_lock_wait_timeout(mut self, timeout: Duration) -> Self {
        self.migration.lock_wait_timeout = Some(timeout);

        self
    }

    /// Runs a typed statement of a migration body under the migration
    /// authorizer; the session's `user_statement`.
    pub(crate) fn execute_migration_statement(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, SqliteError> {
        sqlite::sync::user_begin(self)?;

        let result = self.dispatch(statement, |conn, rendered| {
            run_rendered(conn, rendered, expect)
        });
        let ended = sqlite::sync::user_end(self);

        result.and_then(|outcome| ended.map(|()| outcome))
    }
}
