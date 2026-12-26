//! Preparing and running one statement on a `rusqlite::Connection`.

use rupa_core::exec::Outcome;
use rupa_core::query::Expect;
use rupa_sql::{CachedSql, Keep};
use rusqlite::types::Value as SqlValue;
use rusqlite::{CachedStatement, Connection, Statement as Prepared};

use crate::SqliteError;
use crate::value::{Param, SqliteRows};

/// A prepared statement: kept in the connection's cache, or, when its text was
/// made at run time, prepared for one call or stream alone.
pub(crate) enum Source<'conn> {
    Kept(CachedStatement<'conn>),
    Once(Prepared<'conn>),
}

impl<'conn> std::ops::Deref for Source<'conn> {
    type Target = Prepared<'conn>;

    fn deref(&self) -> &Prepared<'conn> {
        match self {
            Source::Kept(kept) => kept,
            Source::Once(once) => once,
        }
    }
}

impl std::ops::DerefMut for Source<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Source::Kept(kept) => kept,
            Source::Once(once) => once,
        }
    }
}

/// Prepares `sql`: through the connection's statement cache, or, unless `keep`
/// is [`Keep::Cached`], for one call or stream alone, finalized when dropped.
pub(crate) fn prepare<'conn>(
    conn: &'conn Connection,
    sql: &str,
    keep: Keep,
) -> rusqlite::Result<Source<'conn>> {
    Ok(if keep.is_cached() {
        Source::Kept(conn.prepare_cached(sql)?)
    } else {
        Source::Once(conn.prepare(sql)?)
    })
}

/// Runs `sql` with `params` on `conn` and buffers what `expect` asks for.
///
/// A `Keep::Once` statement is finalized after the call.
pub(crate) fn run<P: rusqlite::ToSql>(
    conn: &rusqlite::Connection,
    sql: &str,
    keep: Keep,
    params: impl IntoIterator<Item = P>,
    expect: Expect,
) -> Result<Outcome, SqliteError> {
    let mut stmt = prepare(conn, sql, keep)?;

    read(&mut stmt, params, expect)
}

/// [`run`] for a rendered statement.
pub(crate) fn run_rendered(
    conn: &Connection,
    rendered: &CachedSql,
    expect: Expect,
) -> Result<Outcome, SqliteError> {
    run(
        conn,
        &rendered.sql,
        rendered.keep,
        rendered.params.iter().map(Param),
        expect,
    )
}

/// Runs the prepared `stmt` with `params` and buffers what `expect` asks for.
fn read<P: rusqlite::ToSql>(
    stmt: &mut rusqlite::Statement<'_>,
    params: impl IntoIterator<Item = P>,
    expect: Expect,
) -> Result<Outcome, SqliteError> {
    let params = rusqlite::params_from_iter(params);
    if expect == Expect::Affected {
        return Ok(Outcome::Affected(stmt.execute(params)? as u64));
    }

    let limit = expect.fetch_limit().unwrap_or(usize::MAX);
    let width = stmt.column_count();
    let mut rows = stmt.query(params)?;
    let mut out = Vec::new();
    while out.len() < limit {
        let Some(row) = rows.next()? else { break };
        out.push(
            (0..width)
                .map(|i| row.get::<_, SqlValue>(i))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }

    Ok(Outcome::Rows(Box::new(SqliteRows::new(out))))
}
