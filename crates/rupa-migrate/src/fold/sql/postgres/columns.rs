//! A column with its constraints, a field of a composite type, and the base
//! of a domain.

use crate::Supplied;
use crate::fold::parts::Value;
use crate::fold::sql::change::{DataType, NewColumn, NewKey, Rule};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The keywords that end the expression of a default.
const AFTER_DEFAULT: [&str; 12] = [
    "CONSTRAINT",
    "NOT",
    "NULL",
    "GENERATED",
    "UNIQUE",
    "PRIMARY",
    "CHECK",
    "REFERENCES",
    "COLLATE",
    "DEFERRABLE",
    "INITIALLY",
    "ENFORCED",
];

impl NewColumn {
    /// The column `name` of the type `ty`, which SQL says nothing else of.
    pub(super) const fn new(name: String, ty: DataType) -> Self {
        Self {
            name,
            ty,
            nullable: true,
            supplied: None,
            value: Value::Unsaid,
            docs: None,
        }
    }
}

impl Cursor<'_> {
    /// A column of a table, up to the end. Its keys and checks go to `keys`.
    pub(super) fn column(mut self, keys: &mut Vec<NewKey>) -> Read<NewColumn> {
        let docs = self.statement.around(self.at, self.end);
        let name = self.ident()?;
        let serial = self.serial();
        let mut column = match serial {
            Some(ty) => NewColumn {
                nullable: false,
                supplied: Some(Supplied::Default),
                ..NewColumn::new(name, ty)
            },
            None => NewColumn::new(name, self.data_type()?),
        };

        if column.supplied.is_some() {
            column.value = Value::Expression("nextval".to_owned());
        }

        column.docs = docs;
        self.rules(&mut column, keys)?;

        Ok(column)
    }

    /// A field of a composite type: `name type [COLLATE collation]`.
    pub(super) fn field(&mut self) -> Read<NewColumn> {
        let name = self.ident()?;
        let ty = self.data_type()?;

        self.collation()?;

        Ok(NewColumn::new(name, ty))
    }

    /// The base of the domain `name`, up to the end.
    pub(super) fn domain(mut self, name: String) -> Read<NewColumn> {
        self.eat(&["AS"]);

        let mut base = NewColumn::new(name, self.data_type()?);

        self.rules(&mut base, &mut Vec::new())?;

        Ok(base)
    }

    pub(super) fn collation(&mut self) -> Read<()> {
        if self.eat(&["COLLATE"]) {
            self.name()?;
        }

        Ok(())
    }

    /// The constraints and options after the type of a column.
    fn rules(&mut self, column: &mut NewColumn, keys: &mut Vec<NewKey>) -> Read<()> {
        while !self.is_done() {
            let name = if self.eat(&["CONSTRAINT"]) {
                Some(self.ident()?)
            } else {
                None
            };

            if self.eat(&["NULL"]) {
                continue;
            }

            if self.eat(&["NOT", "NULL"]) {
                column.nullable = false;
                self.eat(&["NO", "INHERIT"]);

                if name.is_some() {
                    keys.push(NewKey {
                        columns: vec![column.name.clone()],
                        ..NewKey::new(name, Rule::NotNull)
                    });
                }
            } else if self.eat(&["DEFAULT"]) {
                (column.supplied, column.value) = self.default_value()?;
            } else if self.eat(&["GENERATED"]) {
                (column.supplied, column.value) = self.generated()?;
                column.nullable &= column.supplied != Some(Supplied::Identity);
            } else if self.eat(&["COLLATE"]) {
                self.name()?;
            } else if self.eat_any(&["COMPRESSION", "STORAGE"]) {
                self.next()?;
            } else if let Some(key) = self.key(name)? {
                keys.push(NewKey {
                    columns: match key.rule {
                        Rule::Check(_) => key.columns,
                        _ => vec![column.name.clone()],
                    },
                    ..key
                });
            } else {
                return Err(Unread);
            }
        }

        Ok(())
    }

    /// The expression of a `DEFAULT`, up to the next constraint.
    pub(super) fn default_value(&mut self) -> Read<(Option<Supplied>, Value)> {
        let text = self.expression(|cursor| cursor.is_any(&AFTER_DEFAULT))?;
        let value = text.split("::").next().unwrap_or(text);
        let bare = value.trim_matches(['(', ')', ' ']);

        if bare.eq_ignore_ascii_case("null") {
            return Ok((None, Value::Null));
        }

        Ok((Some(Supplied::Default), Value::Expression(text.to_owned())))
    }

    /// What follows `GENERATED`.
    pub(super) fn generated(&mut self) -> Read<(Option<Supplied>, Value)> {
        if !self.eat(&["ALWAYS"]) {
            self.expect(&["BY", "DEFAULT"])?;
        }

        self.expect(&["AS"])?;

        if self.eat(&["IDENTITY"]) {
            self.skip_parens()?;

            return Ok((Some(Supplied::Identity), Value::Unsaid));
        }

        let text = self.parens()?.rest().to_owned();

        self.eat_any(&["STORED", "VIRTUAL"]);

        Ok((Some(Supplied::Computed), Value::Expression(text)))
    }
}
