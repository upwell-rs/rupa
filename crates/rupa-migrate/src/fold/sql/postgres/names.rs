//! Names as PostgreSQL takes them: in lower case unless quoted, and cut to 63
//! bytes.

use sqlparser::tokenizer::Token;

use crate::fold::names::{self, Qualified};
use crate::fold::sql::change::{Drop, NewName};
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};

impl Cursor<'_> {
    pub(super) fn ident(&mut self) -> Read<String> {
        let Token::Word(word) = self.next()? else {
            return Err(Unread);
        };
        let name = match word.quote_style {
            Some('"') => word.value.clone(),
            None => word.value.to_ascii_lowercase(),
            Some(_) => return Err(Unread),
        };

        if name.is_empty() {
            return Err(Unread);
        }

        Ok(names::postgres_cut(&name).to_owned())
    }

    /// A name, after its schema if it has one, and that after the database.
    pub(super) fn name(&mut self) -> Read<Qualified> {
        let mut parts = vec![self.ident()?];

        while self.eat_token(&Token::Period) {
            parts.push(self.ident()?);
        }

        if parts.len() > 3 {
            return Err(Unread);
        }

        let name = parts.pop().ok_or(Unread)?;

        Ok(qualified(parts.pop(), name))
    }

    /// `ident, ident` in parentheses.
    pub(super) fn idents(&mut self) -> Read<Vec<String>> {
        self.parens()?
            .items()?
            .into_iter()
            .map(|mut item| {
                let name = item.ident()?;

                item.finish()?;

                Ok(name)
            })
            .collect()
    }

    /// What follows a `DROP` and the kind of what it drops:
    /// `[IF EXISTS] name, .. [CASCADE | RESTRICT]`.
    pub(super) fn drop(mut self) -> Read<Drop> {
        let if_exists = self.eat(&["IF", "EXISTS"]);
        let mut names = vec![self.name()?];

        while self.eat_token(&Token::Comma) {
            names.push(self.name()?);
        }

        let cascade = self.cascade();

        self.finish()?;

        Ok(Drop {
            names,
            if_exists,
            cascade,
        })
    }

    /// `CASCADE` or `RESTRICT`, if one comes next: whether it is the first.
    pub(super) fn cascade(&mut self) -> bool {
        let cascade = self.eat(&["CASCADE"]);

        self.eat(&["RESTRICT"]);

        cascade
    }

    /// `RENAME TO name` or `SET SCHEMA name`, if one comes next.
    pub(super) fn new_name(&mut self) -> Read<Option<NewName>> {
        let name = if self.eat(&["RENAME", "TO"]) {
            NewName::Name(self.ident()?)
        } else if self.eat(&["SET", "SCHEMA"]) {
            NewName::Schema(self.ident()?)
        } else {
            return Ok(None);
        };

        self.finish()?;

        Ok(Some(name))
    }
}
