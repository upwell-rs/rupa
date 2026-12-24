//! What a migration script may hold, and where its statements end.

mod error;
mod mysql;
mod postgres;
mod sqlite;

use std::ops::Range;

use rupa_core::dialect::DialectId;

use error::forbidden;
pub use error::{ScriptError, ScriptRule};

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
/// multi-statement request would run in one implicit transaction. Only
/// dialects whose grammar knows every statement boundary can be split: SQLite
/// trigger bodies, for one, contain unquoted semicolons.
pub fn split_script(sql: &str, dialect: DialectId) -> Result<Vec<Range<usize>>, ScriptError> {
    let script = match dialect {
        DialectId::Postgres => postgres::script(sql)?,
        DialectId::MySql => mysql::script(sql)?,
        _ => return Err(ScriptError::Dialect(dialect)),
    };

    Ok(script.ranges().collect())
}

/// Whether `name` starts with the reserved `_rupa_` prefix, in any case.
pub(crate) fn reserved(name: &str) -> bool {
    name.as_bytes()
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"_rupa_"))
}

#[cfg(test)]
mod tests;
