//! Preparing and running one statement on the executor's client.

use std::sync::Arc;

use futures_util::{StreamExt, TryStreamExt, pin_mut};
use postgres_types::ToSql;
use rupa_core::DialectId;
use rupa_core::error::ResultError;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::prepared::Bound;
use rupa_core::query::Expect;
use rupa_sql::{CachedSql, Keep};

use crate::PgExecutor;
use crate::shared::{Param, ParamRef, PgError, PgRows, lock_timed_out};

impl PgExecutor {
    /// The prepared statement for `sql`, from the cache or prepared now.
    ///
    /// SQL to prepare `Keep::Once` (it holds a name or text made at run time)
    /// is prepared without a lookup and not kept: dropping the statement
    /// closes it on the server.
    pub(crate) async fn prepare(
        &self,
        sql: &Arc<str>,
        keep: Keep,
    ) -> Result<tokio_postgres::Statement, PgError> {
        if !keep.is_cached() {
            return Ok(self.client.prepare(sql).await?);
        }

        if let Some(statement) = self.statements.get(sql) {
            return Ok(statement);
        }

        let statement = self.client.prepare(sql).await?;
        self.statements.insert(sql.clone(), statement.clone());
        Ok(statement)
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    ///
    /// The statement may be stale; prepare it afresh next time.
    pub(crate) async fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let _running = self.gate.statement()?;

        self.clean_owed().await?;
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let prepared = self.prepare(&rendered.sql, rendered.keep).await?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let sending = self.locks.before(statement);
        // A timed lock wait that ran out is an answer, not a failure: the
        // statement is fine, so it stays cached.
        let result = lock_timed_out(statement, self.query(&prepared, &params, expect).await);
        if result.is_err() {
            self.statements.evict(&rendered.sql);
        }

        sending.after(result)
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    pub(crate) async fn dispatch_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let _running = self.gate.statement()?;

        self.clean_owed().await?;
        let rendered = bound.prepared(DialectId::Postgres, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let params: Vec<ParamRef<'_>> = rendered
            .values(bound.values())
            .map_err(ResultError::from)?
            .map(ParamRef)
            .collect();
        let prepared = self.prepare(rendered.sql(), Keep::Cached).await?;
        let sending = self.locks.before(bound.statement());
        let result = lock_timed_out(
            bound.statement(),
            self.query(&prepared, &params, expect).await,
        );
        if result.is_err() {
            self.statements.evict(rendered.sql());
        }

        sending.after(result)
    }

    async fn query<P: ToSql + Sync>(
        &self,
        statement: &tokio_postgres::Statement,
        params: &[P],
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let refs: Vec<&(dyn ToSql + Sync)> =
            params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
        if expect == Expect::Affected {
            return Ok(Outcome::Affected(
                self.client.execute(statement, &refs).await?,
            ));
        }

        let rows = match expect.fetch_limit() {
            None => self.client.query(statement, &refs).await?,
            Some(limit) => {
                let stream = self.client.query_raw(statement, refs).await?;
                pin_mut!(stream);
                stream.take(limit).try_collect().await?
            }
        };
        Ok(Outcome::Rows(Box::new(PgRows::new(rows))))
    }

    /// Runs `rendered` beside an open cursor, whose reading guard stands
    /// in for the busy check.
    pub(crate) async fn beside(
        &self,
        rendered: CachedSql,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let prepared = self.prepare(&rendered.sql, rendered.keep).await?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let result = self.query(&prepared, &params, expect).await;

        if result.is_err() {
            self.statements.evict(&rendered.sql);
        }

        result
    }
}
