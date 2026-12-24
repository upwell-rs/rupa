//! The options of a table.

use super::tokens::{is, text, value};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The only engine that keeps foreign keys, whose tables are read.
const ENGINE: &str = "innodb";

/// The character set that turns text into bytes.
const BINARY: &str = "binary";

/// Options that change nothing a schema holds.
const SKIPPED: [&str; 21] = [
    "AUTOEXTEND_SIZE",
    "AUTO_INCREMENT",
    "AVG_ROW_LENGTH",
    "CHECKSUM",
    "COMPRESSION",
    "CONNECTION",
    "DELAY_KEY_WRITE",
    "ENCRYPTION",
    "ENGINE_ATTRIBUTE",
    "INSERT_METHOD",
    "KEY_BLOCK_SIZE",
    "MAX_ROWS",
    "MIN_ROWS",
    "PACK_KEYS",
    "PASSWORD",
    "ROW_FORMAT",
    "SECONDARY_ENGINE_ATTRIBUTE",
    "STATS_AUTO_RECALC",
    "STATS_PERSISTENT",
    "STATS_SAMPLE_PAGES",
    "TABLESPACE",
];

/// The words that start a query, which would give the table more columns.
const QUERY: [&str; 7] = [
    "AS", "IGNORE", "REPLACE", "SELECT", "TABLE", "VALUES", "WITH",
];

/// Passes one option of a table if one comes next. The comment, if it is that,
/// goes to `comment`: `None` within for none.
pub(super) fn table_option(
    cursor: &mut Cursor<'_>,
    comment: &mut Option<Option<String>>,
) -> Read<bool> {
    if cursor.eat(&["COMMENT"]) {
        *comment = Some(text(cursor)?);

        return Ok(true);
    }

    if cursor.eat(&["ENGINE"]) {
        return if is(value(cursor)?, ENGINE) {
            Ok(true)
        } else {
            Err(Unread)
        };
    }

    if cursor.eat_any(&SKIPPED) {
        value(cursor)?;

        return Ok(true);
    }

    let start = cursor.at;

    cursor.eat(&["DEFAULT"]);

    if character_set(cursor)? {
        return Ok(true);
    }

    cursor.at = start;

    Ok(false)
}

/// Passes `CHARACTER SET name` or `COLLATE name` if one comes next. Text in
/// the set `binary` is of another type, which isn't read here.
pub(super) fn character_set(cursor: &mut Cursor<'_>) -> Read<bool> {
    let found = cursor.eat(&["CHARACTER", "SET"]) || cursor.eat_any(&["CHARSET", "COLLATE"]);

    if found && is(value(cursor)?, BINARY) {
        return Err(Unread);
    }

    Ok(found)
}

/// Passes how a table is partitioned, up to the end, if that comes next. A
/// query may follow it.
pub(super) fn partitioning(cursor: &mut Cursor<'_>) -> Read<bool> {
    let found = cursor.eat(&["PARTITION", "BY"]);

    while found && !cursor.is_done() {
        if cursor.is_any(&QUERY) {
            return Err(Unread);
        }

        cursor.skip_item()?;
    }

    Ok(found)
}
