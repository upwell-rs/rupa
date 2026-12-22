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

        let parts = self
            .parens()?
            .items()?
            .into_iter()
            .map(Self::index_part)
            .collect::<Read<_>>()?;
        let mut included = Vec::new();

        if self.eat(&["INCLUDE"]) {
            included = self.idents()?;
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

    /// One part of a key, up to the end. A part that is no column is a call,
    /// or an expression in parentheses.
    pub(super) fn index_part(mut self) -> Read<NewPart> {
        let start = self.at;
        let expression = self.peek() == Some(&Token::LParen);
        let call = matches!(self.ahead(1), Some(Token::LParen | Token::Period));

        if !expression && !call {
            let column = self.ident()?;

            return Ok(NewPart {
                label: column.clone(),
                part: DatabaseIndexPart::Column(column),
            });
        }

        let label = if expression {
            self.parens()?.label()
        } else {
            self.name()?;
            self.skip_parens()?;

            Self {
                at: start,
                end: self.at,
                ..self
            }
            .label()
        };
        let mut text = self.text_since(start);

        if expression {
            text = &text[1..text.len() - 1];
        }

        if !self.is_done() && !self.is_any(&AFTER_PART) {
            self.name()?;
        }

        Ok(NewPart {
            part: DatabaseIndexPart::Expression(text.trim().to_owned()),
            label: label?,
        })
    }

    /// What PostgreSQL calls the expression up to the end when it names an
    /// index: after its function or column, else after the type it is cast
    /// to, else `expr`.
    fn label(mut self) -> Read<String> {
        while self.peek() == Some(&Token::LParen) {
            let mut outer = self;
            let inner = outer.parens()?;

            if !outer.is_done() && outer.peek() != Some(&Token::DoubleColon) {
                return Ok("expr".to_owned());
            }

            if outer.is_done() {
                self = inner;
            } else {
                let own = inner.label()?;

                return outer.cast_label(own);
            }
        }

        if self.is(&["CASE"]) {
            return Ok("case".to_owned());
        }

        if !matches!(self.peek(), Some(Token::Word(_))) {
            self.skip_item()?;

            return self.cast_label("expr".to_owned());
        }

        let mut name = self.name()?.name;

        if self.peek() == Some(&Token::LParen) {
            let call = self.parens()?;

            if name == "cast" {
                name = call.cast_function()?;
            }
        }

        self.cast_label(name)
    }

    /// The label of `own` after the casts up to the end, which give theirs
    /// only to what has none.
    fn cast_label(mut self, own: String) -> Read<String> {
        let mut label = own;

        while self.eat_token(&Token::DoubleColon) {
            let start = self.at;

            self.data_type()?;

            if label == "expr" {
                label = self.type_label(start);
            }
        }

        if self.is_done() {
            Ok(label)
        } else {
            Ok("expr".to_owned())
        }
    }

    /// The label of `CAST (.. AS type)`, given what is in the parentheses.
    fn cast_function(mut self) -> Read<String> {
        let start = self.at;

        self.expression(|cursor| cursor.is(&["AS"]))?;

        let own = Self {
            at: start,
            end: self.at,
            ..self
        }
        .label()?;

        self.expect(&["AS"])?;

        let start = self.at;

        self.data_type()?;

        Ok(if own == "expr" {
            self.type_label(start)
        } else {
            own
        })
    }

    /// The name PostgreSQL has for the type from the token `start` up to
    /// here.
    fn type_label(&self, start: usize) -> String {
        let mut ty = Self { at: start, ..*self };
        let word = ty
            .name()
            .map_or_else(|Unread| "expr".to_owned(), |name| name.name);

        match word.as_str() {
            "int" | "integer" => "int4".to_owned(),
            "bigint" => "int8".to_owned(),
            "smallint" => "int2".to_owned(),
            "boolean" => "bool".to_owned(),
            "real" => "float4".to_owned(),
            "double" | "float" => "float8".to_owned(),
            "decimal" | "dec" => "numeric".to_owned(),
            "character" | "char" => {
                if ty.is(&["VARYING"]) {
                    "varchar".to_owned()
                } else {
                    "bpchar".to_owned()
                }
            }
            _ => word,
        }
    }
}
