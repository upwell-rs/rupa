//! `CREATE INDEX` and the parts of a key.

use sqlparser::tokenizer::Token;

use crate::DatabaseIndexPart;
use crate::fold::sql::change::{Change, NewIndex, NewPart, Rename};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// What may follow the expression of a key part.
const AFTER_PART: [&str; 5] = ["COLLATE", "ASC", "DESC", "NULLS", "WITH"];

/// Whether an index to create is `UNIQUE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Uniqueness {
    Unique,
    Plain,
}

impl Cursor<'_> {
    /// What follows `CREATE [UNIQUE] INDEX`.
    pub(super) fn create_index(mut self, uniqueness: Uniqueness) -> Read<Change> {
        self.eat(&["CONCURRENTLY"]);

        let if_not_exists = self.eat(&["IF", "NOT", "EXISTS"]);
        let name = if self.is(&["ON"]) {
            None
        } else {
            Some(self.ident()?)
        };

        self.expect(&["ON"])?;
        self.eat(&["ONLY"]);

        let table = self.name()?;

        if self.eat(&["USING"]) {
            self.ident()?;
        }

        let parts = self.index_parts(name.as_deref())?;
        let mut included = Vec::new();

        if self.eat(&["INCLUDE"]) {
            included = self.list(Self::ident)?;
        }

        self.nulls_equal();

        if self.eat(&["WITH"]) {
            self.parens()?;
        }

        if self.eat(&["TABLESPACE"]) {
            self.ident()?;
        }

        let predicate = if self.eat(&["WHERE"]) {
            Some(self.rest().to_owned())
        } else {
            self.finish()?;

            None
        };

        Ok(Change::CreateIndex(NewIndex {
            name,
            table,
            unique: uniqueness == Uniqueness::Unique,
            if_not_exists,
            parts,
            included,
            predicate,
        }))
    }

    /// What follows `ALTER INDEX`. Its other clauses change nothing here.
    pub(super) fn alter_index(mut self) -> Read<Change> {
        let if_exists = self.eat(&["IF", "EXISTS"]);

        if self.is(&["ALL", "IN"]) {
            return Ok(Change::Nothing);
        }

        let name = self.name()?;

        Ok(match self.new_name()? {
            Some(to) => Change::RenameIndex(Rename {
                name,
                to,
                if_exists,
            }),
            None => Change::Nothing,
        })
    }

    /// The parts of the key of the index `name`. One without a name needs what
    /// each part is called.
    pub(super) fn index_parts(&mut self, name: Option<&str>) -> Read<Vec<NewPart>> {
        let parts = self
            .parens()?
            .items()?
            .into_iter()
            .map(Self::index_part)
            .collect::<Read<Vec<_>>>()?;

        if name.is_none() && parts.iter().any(|part| part.label.is_none()) {
            return Err(Unread);
        }

        Ok(parts)
    }

    /// One part of a key, up to the end. A part that is no column is a call,
    /// or an expression in parentheses, which may be a column all the same.
    fn index_part(mut self) -> Read<NewPart> {
        let start = self.at;
        let expression = self.peek() == Some(&Token::LParen);
        let call = matches!(self.ahead(1), Some(Token::LParen | Token::Period));

        if !expression && !call {
            let column = self.ident()?;

            return Ok(NewPart {
                label: Some(column.clone()),
                part: DatabaseIndexPart::Column(column),
                may_be_text: false,
            });
        }

        let own = if expression {
            self.parens()?
        } else {
            self.name()?;
            self.skip_parens()?;

            self.slice(start, self.at)
        };
        let mut text = self.text_since(start);

        if expression {
            text = &text[1..text.len() - 1];
        }

        if !self.is_done() && !self.is_any(&AFTER_PART) {
            self.name()?;
        }

        Ok(NewPart {
            part: match own.only_column() {
                Some(column) => DatabaseIndexPart::Column(column),
                None => DatabaseIndexPart::Expression(text.trim().to_owned()),
            },
            label: own.label().ok(),
            may_be_text: false,
        })
    }
}
