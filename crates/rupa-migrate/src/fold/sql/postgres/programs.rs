//! Statements on what a schema doesn't hold.

use sqlparser::tokenizer::Token;

use crate::fold::names::Qualified;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Called, Change, NewName, Rename};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::mentions::parts;
use crate::fold::sql::reader::{Former, Function};
use crate::fold::types::Drops;

/// How long what a statement creates lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifetime {
    /// Until it is dropped.
    Permanent,
    /// As long as the session at most.
    Temporary,
}

/// When the query of a relation runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fills {
    /// As the relation is created.
    Now,
    /// Whenever the relation is read, or never.
    Later,
}

impl Cursor<'_> {
    /// What follows `CREATE` and the kind of a relation a schema doesn't
    /// hold. Only a materialized view runs its query.
    pub(super) fn create_aside(mut self, lifetime: Lifetime, fills: Fills) -> Read<Change> {
        self.eat(&["IF", "NOT", "EXISTS"]);

        Ok(Change::CreateAside {
            name: self.created(lifetime)?,
            called: match fills {
                Fills::Now => self.called_after_as()?,
                Fills::Later => Called::nothing(),
            },
        })
    }

    /// The name of a relation to create, which if it is temporary is in the
    /// schema of those.
    pub(super) fn created(&mut self, lifetime: Lifetime) -> Read<Qualified> {
        let mut name = self.name()?;

        if lifetime == Lifetime::Temporary {
            name.schema = Some(TEMPORARY.to_owned());
        }

        Ok(name)
    }

    /// What follows `CREATE FUNCTION`: its name, and every other it writes,
    /// also in a string, as `nextval` names a sequence. What a string holds of
    /// its body, `CASCADE` doesn't follow.
    pub(super) fn create_function(mut self) -> Read<Change> {
        let name = self.name()?.name;
        let mut names = Vec::new();
        let mut copied = false;

        while !self.is_done() {
            let mut body = self;
            let mut text = self;
            let mut word = self;

            if body.eat(&["AS"]) && body.string().is_ok() {
                self = body;

                continue;
            }

            if let Ok(text) = text.string() {
                names.extend(parts(&text).map(str::to_owned));
                names.extend(parts(&text).map(str::to_ascii_lowercase));
            } else if let Ok(name) = word.ident() {
                names.push(name);
            }

            copied |= self.next()? == &Token::Mod && self.is(&["TYPE"]);
        }

        Ok(Change::CreateFunction(Function {
            name,
            names,
            copied,
        }))
    }

    /// What follows `ALTER` and the kind of something an expression can name,
    /// such as a function. Only its name matters.
    pub(super) fn alter_named(mut self) -> Read<Change> {
        let name = self.name()?.name;

        self.skip_parens()?;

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
}
