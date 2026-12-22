//! Views, and what a schema doesn't hold: programs, accounts and databases.

use super::read::change;
use super::tokens::name;
use crate::fold::sql::change::{Called, Change};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// What a schema doesn't hold, by the first word of its kind. None of it goes
/// along with something of a table, or changes one.
const OTHER_KINDS: [&str; 15] = [
    "AGGREGATE",
    "DATABASE",
    "EVENT",
    "FUNCTION",
    "INSTANCE",
    "LOGFILE",
    "PROCEDURE",
    "RESOURCE",
    "ROLE",
    "SCHEMA",
    "SERVER",
    "SPATIAL",
    "TABLESPACE",
    "TRIGGER",
    "USER",
];

/// What follows `CREATE` for what isn't a table or an index.
pub(super) fn create_program(mut cursor: Cursor<'_>) -> Read<Change> {
    cursor.eat(&["OR", "REPLACE"]);
    pass_attributes(&mut cursor)?;

    if cursor.eat(&["VIEW"]) {
        cursor.eat(&["IF", "NOT", "EXISTS"]);

        return Ok(Change::CreateAside {
            name: name(&mut cursor)?,
            called: Called::nothing(),
        });
    }

    scheduled(cursor)
}

/// What follows `ALTER` for what isn't a table.
pub(super) fn alter_program(mut cursor: Cursor<'_>) -> Read<Change> {
    pass_attributes(&mut cursor)?;

    if cursor.is(&["VIEW"]) {
        return Ok(Change::Nothing);
    }

    scheduled(cursor)
}

/// What follows `DROP` for what isn't a table, view or index. A database goes
/// with its tables, and may be the migrations' own.
pub(super) fn other(cursor: Cursor<'_>) -> Read<Change> {
    if cursor.is_any(&["DATABASE", "SCHEMA"]) || !cursor.is_any(&OTHER_KINDS) {
        return Err(Unread);
    }

    Ok(Change::Nothing)
}

/// Passes what may stand between `CREATE` and the kind of what it creates: who
/// it runs as, and how.
fn pass_attributes(cursor: &mut Cursor<'_>) -> Read<()> {
    if cursor.is_any(&["ALGORITHM", "DEFINER", "SQL"]) {
        while !cursor.is_any(&["VIEW"]) && !cursor.is_any(&OTHER_KINDS) {
            cursor.next()?;
        }
    }

    Ok(())
}

/// Something of [`OTHER_KINDS`]. The server runs the statement of an event on
/// its own, so that may change no schema.
fn scheduled(mut cursor: Cursor<'_>) -> Read<Change> {
    if !cursor.is_any(&OTHER_KINDS) {
        return Err(Unread);
    }

    if cursor.eat(&["EVENT"]) {
        while !cursor.is_done() && !cursor.eat(&["DO"]) {
            cursor.skip_item()?;
        }

        if !cursor.is_done() && change(cursor)? != Change::Nothing {
            return Err(Unread);
        }
    }

    Ok(Change::Nothing)
}
