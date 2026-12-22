//! Statements on what a schema doesn't hold, and queries.

use std::ops::Range;

use sqlparser::tokenizer::Token;

use crate::fold::names::Qualified;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Change, NewName, Rename};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::reader::Former;
use crate::fold::types::Drops;

/// The functions a migration's queries call that change no schema.
const HARMLESS: [&str; 38] = [
    "setval",
    "nextval",
    "currval",
    "lastval",
    "pg_get_serial_sequence",
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "max",
    "min",
    "count",
    "sum",
    "avg",
    "now",
    "lower",
    "upper",
    "length",
    "concat",
    "format",
    "cast",
    "extract",
    "row",
    "exists",
    "in",
    "any",
    "all",
    "some",
    "array",
    "over",
    "filter",
    "values",
    "to_char",
    "to_regclass",
    "date_trunc",
    "generate_series",
    "gen_random_uuid",
    "current_setting",
];

impl Cursor<'_> {
    /// What follows `CREATE` and the kind of a relation a schema doesn't
    /// hold.
    pub(super) fn create_aside(mut self, temporary: bool) -> Read<Change> {
        self.eat(&["IF", "NOT", "EXISTS"]);

        Ok(Change::CreateAside(self.created(temporary)?))
    }

    /// The name of a relation to create, which if it is `temporary` is in the
    /// schema of those.
    pub(super) fn created(&mut self, temporary: bool) -> Read<Qualified> {
        let mut name = self.name()?;

        if temporary {
            name.schema = Some(TEMPORARY.to_owned());
        }

        Ok(name)
    }

    /// What follows `ALTER` and the kind of something an expression can name,
    /// such as a function. Only its name matters.
    pub(super) fn alter_named(mut self) -> Read<Change> {
        let name = self.name()?.name;

        self.skip_parens()?;

        if !self.is(&["RENAME", "TO"]) && !self.is(&["SET", "SCHEMA"]) {
            return Ok(Change::Nothing);
        }

        Ok(match self.new_name()? {
            Some(to) => Change::RenameNamed(Former::of(&name, &to)),
            None => Change::Nothing,
        })
    }

    /// What follows `ALTER` and the kind of a relation a schema doesn't hold.
    /// Only its name matters.
    pub(super) fn alter_aside(mut self) -> Read<Change> {
        let if_exists = self.eat(&["IF", "EXISTS"]);

        if self.is(&["ALL", "IN"]) {
            return Ok(Change::Nothing);
        }

        let name = self.name()?;

        if !self.is(&["RENAME", "TO"]) && !self.is(&["SET", "SCHEMA"]) {
            return Ok(Change::Nothing);
        }

        Ok(match self.new_name()? {
            Some(to) => Change::RenameAside(Rename {
                name,
                to,
                if_exists,
            }),
            None => Change::Nothing,
        })
    }

    /// What follows `DROP` and the kind of something an expression can name,
    /// such as a function. Without `CASCADE` nothing names it.
    pub(super) fn drop_named(mut self) -> Read<Change> {
        let mut names = Vec::new();

        self.eat(&["IF", "EXISTS"]);

        loop {
            names.push(self.name()?.name);
            self.skip_parens()?;

            if !self.eat_token(&Token::Comma) {
                break;
            }
        }

        Ok(if self.cascade() == Drops::Cascade {
            Change::DropNamed(names)
        } else {
            Change::Nothing
        })
    }

    /// What follows `CREATE SCHEMA`. One with a table or another object in it
    /// isn't read.
    pub(super) fn create_schema(mut self) -> Read<Change> {
        self.eat(&["IF", "NOT", "EXISTS"]);

        if !self.is(&["AUTHORIZATION"]) {
            self.ident()?;
        }

        if self.eat(&["AUTHORIZATION"]) {
            self.ident()?;
        }

        self.finish()?;

        Ok(Change::CreateSchema)
    }

    /// What follows `ALTER SCHEMA`.
    pub(super) fn alter_schema(mut self) -> Read<Change> {
        let name = self.ident()?;

        Ok(match self.new_name()? {
            Some(NewName::Name(to)) => Change::RenameSchema { name, to },
            Some(NewName::Schema(_)) => return Err(Unread),
            None => Change::Nothing,
        })
    }

    /// What follows `DROP SCHEMA`. Without `CASCADE` it is empty.
    pub(super) fn drop_schema(self) -> Read<Change> {
        let drop = self.drop()?;

        Ok(if drop.drops == Drops::Cascade {
            Change::DropSchemas(drop.names.into_iter().map(|name| name.name).collect())
        } else {
            Change::Nothing
        })
    }

    /// A query from its first keyword on. It changes nothing unless it makes
    /// a table or calls a function that may.
    pub(super) fn query(mut self) -> Read<Change> {
        while !self.is_done() && !self.is_any(&["SELECT", "INSERT", "UPDATE", "DELETE", "MERGE"]) {
            self.skip_item()?;
        }

        if !self.is_done() && !self.is(&["SELECT"]) {
            return self.data();
        }

        let start = self.at;

        while !self.is_done() {
            if self.eat(&["INTO"]) {
                return self.select_into();
            }

            self.skip_item()?;
        }

        self.at = start;

        if self.calls(start..self.end) {
            Err(Unread)
        } else {
            Ok(Change::Nothing)
        }
    }

    /// What follows `EXPLAIN`, which with `ANALYZE` runs the statement.
    pub(super) fn explain(self) -> Change {
        if self.calls(self.at..self.end) {
            Change::Calls
        } else {
            Change::Nothing
        }
    }

    /// Whether a function that may change a schema is called in `tokens`.
    fn calls(&self, mut tokens: Range<usize>) -> bool {
        tokens.any(|at| {
            let call = Self { at, ..*self };

            call.ahead(1) == Some(&Token::LParen) && !call.is_harmless()
        })
    }

    /// Whether the token here, which parentheses follow, isn't the name of a
    /// function that may change a schema.
    fn is_harmless(&self) -> bool {
        !matches!(self.peek(), Some(Token::Word(_)))
            || self.is_any(&HARMLESS)
            || self.is_any(&[
                "AS", "FROM", "WHERE", "AND", "OR", "NOT", "ON", "JOIN", "SELECT",
            ])
            || self.is_any(&[
                "BY",
                "THEN",
                "ELSE",
                "WHEN",
                "UNION",
                "EXCEPT",
                "INTERSECT",
                "LATERAL",
                "MATERIALIZED",
                "DISTINCT",
                "HAVING",
                "CONFLICT",
                "USING",
                "SET",
                "INSERT",
            ])
    }

    /// What follows `INTO`, which makes a table.
    fn select_into(mut self) -> Read<Change> {
        if !self.eat_any(&["TEMP", "TEMPORARY"]) {
            return Err(Unread);
        }

        self.eat(&["TABLE"]);

        Ok(Change::CreateAside(self.created(true)?))
    }

    /// A change of rows. One of PostgreSQL's own catalog changes the schema
    /// behind its back, and so may a function it calls.
    pub(super) fn data(mut self) -> Read<Change> {
        self.next()?;
        self.eat_any(&["INTO", "FROM"]);
        self.eat(&["ONLY"]);

        let before = 0..self.at;
        let target = self.name()?;
        let catalog = target.name.starts_with("pg_")
            || target
                .schema
                .is_some_and(|schema| schema.starts_with("pg_") && schema != TEMPORARY);

        if catalog {
            Err(Unread)
        } else if self.calls(before) || self.calls(self.at..self.end) {
            Ok(Change::Calls)
        } else {
            Ok(Change::Nothing)
        }
    }
}
