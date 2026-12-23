//! Which statement comes, by its leading keywords.

use sqlparser::tokenizer::Token;

use super::alter::alter_table;
use super::indexes::create_index;
use super::tables::create_table;
use super::tokens::{ident, name};
use crate::ObjectKind;
use crate::fold::expression::is_any;
use crate::fold::sql::change::{Change, Drop};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::lifetime::Lifetime;
use crate::fold::sql::named::{DropObjects, Existing, Named, NewObject};
use crate::fold::sql::statement::Statement;
use crate::fold::types::Drops;

/// Statements that change no schema, whatever follows.
const SKIPPED: [&str; 6] = [
    "ANALYZE", "EXPLAIN", "REINDEX", "SELECT", "VACUUM", "VALUES",
];

/// Statements that change the rows of the table they name first.
const WRITES: [&str; 4] = ["DELETE", "INSERT", "REPLACE", "UPDATE"];

/// The tables SQLite keeps the schema in.
const CATALOG: [&str; 4] = [
    "sqlite_master",
    "sqlite_schema",
    "sqlite_temp_master",
    "sqlite_temp_schema",
];

/// Settings that open the catalog to writes, or change what a rename does.
const PRAGMAS: [&str; 3] = ["legacy_alter_table", "schema_version", "writable_schema"];

/// What `statement` changes.
pub(in crate::fold::sql) fn read(statement: &Statement<'_>) -> Change {
    change(Cursor::new(statement)).unwrap_or(Change::Unreadable)
}

/// What the statement at `cursor` changes.
fn change(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.is_any(&SKIPPED) {
        return Ok(Change::Nothing);
    }

    if cursor.eat_any(&WRITES) {
        return write(cursor);
    }

    if cursor.eat(&["WITH"]) {
        return with(cursor);
    }

    if cursor.eat(&["PRAGMA"]) {
        return pragma(cursor);
    }

    if cursor.eat(&["CREATE"]) {
        return create(cursor);
    }

    if cursor.eat(&["ALTER", "TABLE"]) {
        return alter_table(cursor);
    }

    if cursor.eat(&["DROP"]) {
        return drop_kind(cursor);
    }

    Err(Unread)
}

/// What follows the keyword of a statement that writes rows.
fn write(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.eat(&["OR"]) {
        cursor.next()?;
    }

    cursor.eat_any(&["INTO", "FROM"]);

    let mut table = ident(&mut cursor)?;

    if cursor.eat_token(&Token::Period) {
        table = ident(&mut cursor)?;
    }

    if is_any(&table, &CATALOG) {
        return Err(Unread);
    }

    Ok(Change::Nothing)
}

/// What follows `WITH`: a query, or a statement that writes rows after it.
fn with(mut cursor: Cursor<'_>) -> Read<Change> {
    let mut writes = false;
    let mut catalog = false;

    while !cursor.is_done() {
        writes |= cursor.is_any(&WRITES);
        catalog |= ident(&mut cursor).is_ok_and(|name| is_any(&name, &CATALOG));
    }

    if writes && catalog {
        return Err(Unread);
    }

    Ok(Change::Nothing)
}

/// What follows `PRAGMA`.
fn pragma(mut cursor: Cursor<'_>) -> Read<Change> {
    let mut setting = ident(&mut cursor)?;

    if cursor.eat_token(&Token::Period) {
        setting = ident(&mut cursor)?;
    }

    if is_any(&setting, &PRAGMAS) && !cursor.is_done() {
        return Err(Unread);
    }

    Ok(Change::Nothing)
}

fn create(mut cursor: Cursor<'_>) -> Read<Change> {
    let lifetime = if cursor.eat_any(&["TEMP", "TEMPORARY"]) {
        Lifetime::Temporary
    } else {
        Lifetime::Permanent
    };

    if cursor.eat(&["TABLE"]) {
        return create_table(cursor, lifetime);
    }

    if cursor.eat(&["VIEW"]) {
        let kept = cursor.eat(&["IF", "NOT", "EXISTS"]);
        let name = lifetime.placed(name(&mut cursor)?);

        return Ok(NewObject::new(
            Named::new(ObjectKind::View, name),
            Existing::of(false, kept),
        )
        .into());
    }

    if cursor.eat(&["TRIGGER"]) {
        return create_trigger(cursor, lifetime);
    }

    create_index(cursor)
}

/// What follows `CREATE TRIGGER`. What it runs isn't looked into.
fn create_trigger(mut cursor: Cursor<'_>, lifetime: Lifetime) -> Read<Change> {
    let kept = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let own = lifetime.placed(name(&mut cursor)?);

    while !cursor.eat(&["ON"]) {
        cursor.next()?;
    }

    let table = name(&mut cursor)?;

    Ok(NewObject::new(Named::trigger(own, table), Existing::of(false, kept)).into())
}

/// What follows `DROP`.
fn drop_kind(mut cursor: Cursor<'_>) -> Read<Change> {
    let object = if cursor.eat(&["VIEW"]) {
        Some(ObjectKind::View)
    } else if cursor.eat(&["TRIGGER"]) {
        Some(ObjectKind::Trigger)
    } else {
        None
    };
    let kind = if object.is_some() || cursor.eat(&["TABLE"]) {
        Change::DropTables
    } else {
        cursor.expect(&["INDEX"])?;

        Change::DropIndexes
    };
    let if_exists = cursor.eat(&["IF", "EXISTS"]);
    let names = vec![name(&mut cursor)?];

    cursor.finish()?;

    if let Some(object) = object {
        return Ok(Change::DropObjects(DropObjects {
            objects: names
                .into_iter()
                .map(|name| Named::new(object, name))
                .collect(),
            if_exists,
            drops: Drops::Alone,
        }));
    }

    Ok(kind(Drop {
        names,
        if_exists,
        drops: Drops::Alone,
    }))
}
