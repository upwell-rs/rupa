//! Validating a script and finding where its statements end, per dialect.

use std::ops::Range;

use rupa_core::dialect::DialectId;

use super::{ScriptError, mysql, postgres, sqlite};

/// Lexically prevalidates a whole script with the session dialect's grammar.
///
/// Dialects without an implemented grammar fail explicitly instead of being
/// scanned with rules that could misread their escapes or quoting. Drivers
/// without a native authorizer also validate rendered raw queries with it.
pub fn validate_script(sql: &str, dialect: DialectId) -> Result<(), ScriptError> {
    match dialect {
        DialectId::Sqlite => sqlite::validate(sql),
        DialectId::Postgres => postgres::script(sql).map(drop),
        DialectId::MySql => mysql::script(sql).map(drop),
        _ => Err(ScriptError::Dialect(dialect)),
    }
}

/// Validates a whole script, then returns the source byte range of each of
/// its statements, without terminating semicolons, comment-only or empty ones.
///
/// Drivers use it to dispatch statements one at a time where a single
/// multi-statement request would run in one implicit transaction. A SQLite
/// trigger is one statement with the semicolons of its body.
pub fn split_script(sql: &str, dialect: DialectId) -> Result<Vec<Range<usize>>, ScriptError> {
    let script = match dialect {
        DialectId::Postgres => postgres::script(sql)?,
        DialectId::MySql => mysql::script(sql)?,
        DialectId::Sqlite => sqlite::script(sql)?,
        _ => return Err(ScriptError::Dialect(dialect)),
    };

    Ok(script.ranges().collect())
}
