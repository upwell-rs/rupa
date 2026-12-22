//! `COMMENT ON`.

use sqlparser::tokenizer::Token;

use crate::fold::sql::change::{Change, Commented};
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};

impl Cursor<'_> {
    /// What follows `COMMENT ON`. An empty comment removes the one there is.
    pub(super) fn comment(mut self) -> Read<Change> {
        let on = if self.eat(&["TABLE"]) {
            Commented::Table(self.name()?)
        } else if self.eat(&["TYPE"]) || self.eat(&["DOMAIN"]) {
            Commented::Type(self.name()?)
        } else if self.eat(&["COLUMN"]) {
            let mut parts = vec![self.ident()?];

            while self.eat_token(&Token::Period) {
                parts.push(self.ident()?);
            }

            let name = parts.pop().ok_or(Unread)?;
            let of = parts.pop().ok_or(Unread)?;

            Commented::Column {
                of: qualified(parts.pop(), of),
                name,
            }
        } else {
            return Ok(Change::Nothing);
        };

        self.expect(&["IS"])?;

        let text = if self.eat(&["NULL"]) {
            None
        } else {
            Some(self.string()?).filter(|text| !text.is_empty())
        };

        self.finish()?;

        Ok(Change::Comment { on, text })
    }
}
