//! The bind path: a statement rendered, its values bound and it run.

use std::sync::Arc;

use rupa_core::Value;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_sql::CachedSql;
use sqlx::Arguments as _;

use super::SqlxExecutor;
use crate::composites::Connection;
use crate::rows::SqlxRows;
use crate::{Backend, SqlxError};

impl<DB: Backend> SqlxExecutor<DB> {
    /// Runs `statement` on the locked `conn`. Rendered SQL is cached by
    /// statement shape; sqlx caches prepared statements by SQL text: a
    /// repeated query skips both.
    pub(super) async fn run_on(
        &self,
        conn: &mut Connection<DB>,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;

        self.run_rendered(conn, &rendered, expect).await
    }

    /// Runs the `rendered` statement on the locked `conn`.
    pub(crate) async fn run_rendered(
        &self,
        conn: &mut Connection<DB>,
        rendered: &CachedSql,
        expect: Expect,
    ) -> Result<Outcome, SqlxError> {
        let args = arguments(conn, &rendered.params)
            .await
            .map_err(|e| self.failed(e))?;
        let result = if expect == Expect::Affected {
            DB::execute(conn, Arc::clone(&rendered.sql), args, rendered.keep)
                .await
                .map(Outcome::Affected)
        } else {
            DB::fetch(
                conn,
                Arc::clone(&rendered.sql),
                args,
                rendered.keep,
                expect.fetch_limit(),
            )
            .await
            .map(|rows| Outcome::Rows(Box::new(SqlxRows::<DB>::new(rows))))
        };

        result.map_err(|e| self.failed(e))
    }
}

/// `values` bound in order, once their composite types are checked on
/// `conn`.
pub(crate) async fn arguments<DB: Backend>(
    conn: &mut Connection<DB>,
    values: &[Value],
) -> Result<DB::Arguments, SqlxError> {
    let mut args = DB::Arguments::default();

    DB::resolve(&mut conn.raw, &mut conn.composites, values).await?;
    args.reserve(values.len(), 0);

    for value in values {
        DB::bind(&mut args, value, &conn.composites).map_err(sqlx::Error::Encode)?;
    }

    Ok(args)
}
