//! `CREATE TABLE`.

use crate::fold::sql::change::{Change, NewTable};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::lifetime::{Lifetime, TEMPORARY};
use crate::fold::sql::named::NewObject;

impl Cursor<'_> {
    /// What follows `CREATE TABLE`. The rows of a temporary table live beside
    /// the schema, whatever fills it.
    pub(super) fn create_table(mut self, lifetime: Lifetime) -> Read<Change> {
        let docs = self.statement.above(0);
        let if_not_exists = self.eat(&["IF", "NOT", "EXISTS"]);
        let name = lifetime.placed(self.name()?);

        if name.schema.as_deref() == Some(TEMPORARY) {
            return Ok(NewObject {
                called: self.called_after_as()?,
                ..NewObject::temporary(name)
            }
            .into());
        }

        let mut columns = Vec::new();
        let mut keys = Vec::new();

        for item in self.parens()?.items()? {
            if item.is_any(&["LIKE"]) {
                return Err(Unread);
            }

            if item.is_table_key() {
                keys.push(item.table_key()?);
            } else {
                columns.push(item.column(&mut keys)?);
            }
        }

        self.table_options()?;

        Ok(Change::CreateTable(NewTable {
            name,
            if_not_exists,
            columns,
            keys,
            comment: None,
            docs,
        }))
    }

    /// The clauses after the columns of a table, up to the end. One it
    /// doesn't know may give the table more columns, as `INHERITS` does.
    fn table_options(&mut self) -> Read<()> {
        while !self.is_done() {
            if self.eat(&["PARTITION", "BY"]) {
                self.ident()?;
                self.parens()?;
            } else if self.eat(&["USING"]) || self.eat(&["TABLESPACE"]) {
                self.ident()?;
            } else if self.eat(&["WITH"]) {
                self.parens()?;
            } else {
                self.expect(&["WITHOUT", "OIDS"])?;
            }
        }

        Ok(())
    }
}
