//! Preparing, running and reporting one statement on the executor's client.

use std::sync::Arc;

use postgres::Client;
use postgres::fallible_iterator::FallibleIterator;
use postgres::types::ToSql;
use rupa_core::DialectId;
use rupa_core::error::ResultError;
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::observe::{Report, SqlText, StatementInfo};
use rupa_core::prepared::Bound;
use rupa_core::query::Expect;
use rupa_driver_tokio_postgres::shared::{Param, ParamRef, PgRows, lock_timed_out};
use rupa_sql::Keep;

use crate::{PgError, PgExecutor};

impl PgExecutor {
    /// The prepared statement for `sql`, from the cache or prepared now.
    ///
    /// SQL to prepare `Keep::Once` (it holds a name or text made at run time)
    /// is prepared without a lookup and not kept: dropping the statement
    /// closes it on the server.
    pub(crate) fn prepare(
        &self,
        client: &mut Client,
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

    /// Runs `send`, which prepares and sends `statement`, and reports it if
    /// `report` says so. `sql` is its text, if that may be reported.
    pub(crate) fn reporting<T>(
        &self,
        report: Report,
        statement: &Statement,
        sql: Option<&str>,
        send: impl FnOnce() -> Result<T, PgError>,
    ) -> Result<T, PgError> {
        let info = StatementInfo::new(DialectId::Postgres, statement, SqlText::from(sql));

        report.now(info, self.slow, send)
    }

    /// Prepares `sql`, the rendering of `statement`, runs it with `params` on
    /// the locked `client`, and evicts it if it fails.
    fn send<P: ToSql + Sync>(
        &self,
        client: &mut Client,
        statement: &Statement,
        (sql, keep): (&Arc<str>, Keep),
        params: &[P],
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let prepared = self.prepare(client, sql, keep)?;
        let result = lock_timed_out(statement, query(client, &prepared, params, expect));

        if result.is_err() {
            self.statements.evict(sql);
        }

        result
    }

    /// Rendered SQL is cached by statement shape, prepared statements by
    /// SQL text: a repeated query skips both rendering and parsing.
    ///
    /// A statement that fails may be stale, so it is prepared afresh next
    /// time. A timed lock wait that ran out is an answer, not a failure: the
    /// statement is fine, so it stays cached.
    pub(crate) fn dispatch(
        &self,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, PgError> {
        let mut client = self.lock()?;

        self.clean_on(&mut client)?;

        self.send_rendered(&mut client, statement, expect, report)
    }

    /// Runs `statement` on the locked `client` beside an open cursor.
    pub(crate) fn beside(
        &self,
        client: &mut Client,
        statement: &Statement,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        self.send_rendered(client, statement, expect, Report::Observed)
    }

    /// Renders `statement` and runs it on the locked `client`.
    fn send_rendered(
        &self,
        client: &mut Client,
        statement: &Statement,
        expect: Expect,
        report: Report,
    ) -> Result<Outcome, PgError> {
        let rendered = rupa_sql::render_cached(statement, &self.dialect)?;
        let params: Vec<Param<'_>> = rendered.params.iter().map(Param).collect();
        let sql = (&rendered.sql, rendered.keep);

        self.reporting(report, statement, rendered.reported(), || {
            self.send(client, statement, sql, &params, expect)
        })
    }

    /// A statement built once, rendered once and prepared by its SQL text,
    /// with the call's values bound borrowed.
    pub(crate) fn dispatch_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> Result<Outcome, PgError> {
        let rendered = bound.prepared(DialectId::Postgres, |statement| {
            rupa_sql::prepare(statement, &self.dialect)
        })?;
        let params: Vec<ParamRef<'_>> = rendered
            .values(bound.values())
            .map_err(ResultError::from)?
            .map(ParamRef)
            .collect();
        let statement = bound.statement();
        let sql = (rendered.sql(), Keep::Cached);
        let mut client = self.lock()?;

        self.clean_on(&mut client)?;

        self.reporting(Report::Observed, statement, rendered.reported(), || {
            self.send(&mut client, statement, sql, &params, expect)
        })
    }
}

/// Runs a prepared `statement` with `params` on `client`.
fn query<P: ToSql + Sync>(
    client: &mut Client,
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
