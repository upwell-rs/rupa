//! Running one statement or script on a `mysql::Conn`.

use mysql::prelude::Queryable;
use rupa_core::exec::Outcome;
use rupa_core::query::Expect;
use rupa_sql::script::{Backslash, Grammar, Script};

use crate::MySqlError;
use crate::value::MyRows;

/// How [`MySqlExecutor::script`] reads a script: the session's `sql_mode`
/// may have been changed by the script or the caller, so it is not assumed.
const SCRIPT: Grammar = Grammar::MySql(Backslash::Unknown);

/// Prepares `sql` for one call, whose caller closes it on the server
/// afterwards instead of leaving it in the connection's statement cache.
///
/// The `mysql` crate has no prepare that bypasses that cache: the statement
/// takes a slot of it until it is closed, so with a full cache the least
/// recently used statement is closed to make room, and prepared again when it
/// is next needed.
pub(crate) fn prepare_once(
    conn: &mut mysql::Conn,
    sql: &str,
) -> Result<mysql::Statement, mysql::Error> {
    conn.prep(sql)
}

/// Runs `body` with `sql` prepared for this call alone ([`prepare_once`]).
///
/// A failed close is ignored: `COM_STMT_CLOSE` has no reply, so the next
/// statement on the broken connection reports the failure, and reporting it
/// here would make a caller repeat a write that happened.
pub(crate) fn once<T>(
    conn: &mut mysql::Conn,
    sql: &str,
    body: impl FnOnce(&mut mysql::Conn, &mysql::Statement) -> Result<T, MySqlError>,
) -> Result<T, MySqlError> {
    let prepared = prepare_once(conn, sql)?;
    let result = body(conn, &prepared);
    let _ = conn.close(prepared);

    result
}

/// Runs `statement` on `conn` and buffers what `expect` asks for.
pub(crate) fn read<S: mysql::prelude::AsStatement>(
    conn: &mut mysql::Conn,
    statement: S,
    params: mysql::Params,
    expect: Expect,
) -> Result<Outcome, MySqlError> {
    if expect == Expect::Affected {
        conn.exec_drop(statement, params)?;
        return Ok(Outcome::Affected(conn.affected_rows()));
    }

    let limit = expect.fetch_limit().unwrap_or(usize::MAX);
    let mut rows = Vec::new();
    for row in conn.exec_iter(statement, params)? {
        if rows.len() == limit {
            break;
        }

        rows.push(row?.unwrap());
    }

    Ok(Outcome::Rows(Box::new(MyRows::new(rows))))
}

/// Runs a script on `conn`, statement by statement, once all of it split.
pub(crate) fn script(conn: &mut mysql::Conn, sql: &str) -> Result<(), MySqlError> {
    for statement in Script::parse(sql, SCRIPT)?.statements() {
        run_text(conn, statement)?;
    }

    Ok(())
}

/// Runs `sql` as text and reads every row of every result it returns, so an
/// error the server sends mid-result fails the call: `query_drop` drops it,
/// and a script whose `SELECT` the server interrupted (a killed query, an
/// application's `max_execution_time`) would then succeed.
pub(crate) fn run_text(conn: &mut mysql::Conn, sql: &str) -> Result<(), mysql::Error> {
    let mut result = conn.query_iter(sql)?;

    while let Some(set) = result.iter() {
        for row in set {
            row?;
        }
    }

    Ok(())
}
