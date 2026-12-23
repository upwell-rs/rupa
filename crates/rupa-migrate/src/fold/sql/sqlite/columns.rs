//! Columns, and what is written after their type.

use sqlparser::tokenizer::Token;

use super::data_types::{data_type, number};
use super::keys::{Key, KeyPart, check, deferral, on_conflict, references};
use super::tokens::ident;
use crate::Supplied;
use crate::fold::parts::Value;
use crate::fold::sql::change::{NewColumn, NewKey, Rule};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// A column, and how SQLite compares its text.
#[derive(Debug)]
pub(super) struct Column {
    pub(super) new: NewColumn,
    pub(super) collation: Option<String>,
}

/// A column, up to the end. Its keys and checks go to `keys`.
pub(super) fn column(mut cursor: Cursor<'_>, keys: &mut Vec<Key>) -> Read<Column> {
    let docs = cursor.statement.around(cursor.at, cursor.end);
    let name = ident(&mut cursor)?;
    let ty = data_type(&mut cursor)?;
    let mut column = Column {
        new: NewColumn {
            docs,
            ..NewColumn::new(name, ty)
        },
        collation: None,
    };

    while !cursor.is_done() {
        constraint(&mut cursor, &mut column, keys)?;
    }

    Ok(column)
}

/// One constraint of `column`. The last of several of a kind wins.
fn constraint(cursor: &mut Cursor<'_>, column: &mut Column, keys: &mut Vec<Key>) -> Read<()> {
    let new = &mut column.new;

    if cursor.eat(&["CONSTRAINT"]) {
        ident(cursor)?;
    } else if cursor.eat(&["PRIMARY", "KEY"]) {
        let descending = cursor.eat(&["DESC"]);

        cursor.eat(&["ASC"]);
        on_conflict(cursor)?;
        cursor.eat(&["AUTOINCREMENT"]);
        keys.push(Key::Primary {
            parts: vec![KeyPart::of(&new.name)],
            rowid: !descending,
        });
    } else if cursor.eat(&["UNIQUE"]) {
        on_conflict(cursor)?;
        keys.push(Key::Unique(vec![KeyPart::of(&new.name)]));
    } else if cursor.eat(&["NOT", "NULL"]) {
        on_conflict(cursor)?;
        new.nullable = false;
    } else if cursor.eat(&["NULL"]) {
        on_conflict(cursor)?;
    } else if cursor.is(&["CHECK"]) {
        keys.push(Key::Other(check(cursor)?));
    } else if cursor.eat(&["DEFAULT"]) {
        (new.supplied, new.value) = default_value(cursor)?;
    } else if cursor.eat(&["COLLATE"]) {
        column.collation = Some(ident(cursor)?);
    } else if cursor.is(&["REFERENCES"]) {
        keys.push(Key::Other(NewKey {
            columns: vec![new.name.clone()],
            ..NewKey::new(None, Rule::Foreign(references(cursor)?))
        }));
    } else if cursor.is(&["GENERATED", "ALWAYS"]) || cursor.is(&["AS"]) {
        cursor.eat(&["GENERATED", "ALWAYS"]);
        cursor.expect(&["AS"])?;
        new.value = Value::Expression(cursor.parens()?.rest().to_owned());
        new.supplied = Some(Supplied::Computed);
        cursor.eat_any(&["STORED", "VIRTUAL"]);
    } else if !deferral(cursor)? {
        return Err(Unread);
    }

    Ok(())
}

/// What the default that comes next supplies. A `NULL` supplies nothing, in
/// parentheses or not.
fn default_value(cursor: &mut Cursor<'_>) -> Read<(Option<Supplied>, Value)> {
    let start = cursor.at;

    match cursor.peek().ok_or(Unread)? {
        Token::LParen => cursor.skip_item()?,
        Token::Plus | Token::Minus | Token::Number(..) => number(cursor)?,
        Token::HexStringLiteral(_) => cursor.at += 1,
        _ if cursor.eat(&["NULL"]) => {}
        _ => drop(ident(cursor)?),
    }

    let written = cursor.text_since(start);
    let inner = written
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(written)
        .trim();

    if inner
        .trim_matches(['(', ' ', ')'])
        .eq_ignore_ascii_case("NULL")
    {
        return Ok((None, Value::Null));
    }

    Ok((Some(Supplied::Default), Value::Expression(inner.to_owned())))
}
