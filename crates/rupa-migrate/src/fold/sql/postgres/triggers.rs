//! Triggers.

use sqlparser::tokenizer::Token;

use crate::fold::names::Qualified;
use crate::fold::sql::change::Change;
use crate::fold::sql::cursor::{Cursor, Read, qualified};
use crate::fold::sql::named::{DropObjects, Existing, Missing, Named, NewObject};
use crate::fold::sql::objects::{Links, Origin, Query, Reference, Scope, Seen, Source};

/// The names a trigger has for the row it runs for.
const ROWS: [&str; 2] = ["new", "old"];

impl Cursor<'_> {
    /// What follows `CREATE TRIGGER`: its name, the table, the columns whose
    /// change it waits for or compares, and the function it executes.
    pub(super) fn create_trigger(mut self, existing: Existing) -> Read<Change> {
        let name = self.ident()?;
        let mut links = Links::new();
        let mut columns = Vec::new();

        while !self.eat(&["ON"]) {
            if self.eat(&["UPDATE", "OF"]) {
                columns.push(self.ident()?);

                while self.eat_token(&Token::Comma) {
                    columns.push(self.ident()?);
                }
            } else {
                self.next()?;
            }
        }

        let table = self.name()?;
        let row = |alias: &str| Source {
            alias: alias.to_owned(),
            origin: Origin::Relation(table.clone()),
            columns: Vec::new(),
        };

        links.queries.push(Query {
            sources: ROWS.map(row).into(),
            named: columns.into_iter().map(Reference::value).collect(),
            ..Query::default()
        });

        let outer = Some(Scope {
            at: 0,
            seen: Seen::ALL,
        });

        while !self.eat(&["EXECUTE"]) {
            if self.eat(&["WHEN"]) {
                links.extend(self.parens()?.links(None), outer);
            } else {
                self.next()?;
            }
        }

        self.eat_any(&["FUNCTION", "PROCEDURE"]);
        links.executes = Some(self.name()?);

        let object = NewObject {
            links,
            ..NewObject::new(Named::trigger(on(&table, name), table), existing)
        };

        Ok(object.into())
    }

    /// `name ON table`.
    fn trigger(&mut self) -> Read<Named> {
        let name = self.ident()?;

        self.expect(&["ON"])?;

        let table = self.name()?;

        Ok(Named::trigger(on(&table, name), table))
    }

    /// What follows `ALTER TRIGGER`.
    pub(super) fn alter_trigger(mut self) -> Read<Change> {
        let object = self.trigger()?;

        self.alter_object(object, Missing::Refuse)
    }

    /// What follows `DROP TRIGGER`.
    pub(super) fn drop_trigger(mut self) -> Read<Change> {
        let if_exists = self.if_exists();
        let objects = vec![self.trigger()?];
        let drops = self.cascade();

        self.finish()?;

        Ok(Change::DropObjects(DropObjects {
            objects,
            if_exists,
            drops,
        }))
    }
}

/// The trigger `name` in the schema of `table`.
fn on(table: &Qualified, name: String) -> Qualified {
    qualified(table.schema.clone(), name)
}
