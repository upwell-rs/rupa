//! What a name in a query is of by its place: a relation, a function, a type,
//! or a column of one of the relations the query reads.

use sqlparser::tokenizer::Token;

use super::links::{Holds, Part, Reading};
use super::queries::{is_known_call, is_syntax};
use crate::fold::expression::is_any;
use crate::fold::names::Qualified;
use crate::fold::sql::change::{BaseType, DataType};
use crate::fold::sql::cursor::{Cursor, qualified};
use crate::fold::sql::objects::{Place, Reference};

/// Words before a name that is no column: a collation, a window, what `IS`
/// tests, and what follows an item of `ORDER BY` or `FETCH`.
const BEFORE_OTHERS: [&str; 9] = [
    "COLLATE",
    "OVER",
    "WINDOW",
    "IS",
    "ASC",
    "DESC",
    "FETCH",
    "WITH",
    "RETURNING",
];

/// What can follow a whole item of `ORDER BY`.
const AFTER_ORDERED: [&str; 4] = ["ASC", "DESC", "NULLS", "USING"];

/// Words that together are syntax, so that the first is no column.
const PHRASES: [[&str; 2]; 3] = [
    ["CURRENT", "ROW"],
    ["UNBOUNDED", "PRECEDING"],
    ["UNBOUNDED", "FOLLOWING"],
];

impl Reading<'_> {
    /// Adds a column the query here names.
    pub(super) fn refer(&mut self, own: Reference) {
        let seen = self.top().seen;

        self.links.every |= own.column.is_none();
        self.query().named.push(Reference { seen, ..own });
    }

    /// Reads the type something is cast to.
    pub(super) fn cast(&mut self) {
        let mut ahead = self.cursor;

        match ahead.data_type() {
            Ok(ty) => {
                self.cursor = ahead;
                self.name_type(ty);
            }
            Err(_) => self.cursor.at += 1,
        }
    }

    /// Adds `ty` to what is named, unless it is one of PostgreSQL's own.
    fn name_type(&mut self, ty: DataType) {
        if let BaseType::Named { name, .. } = ty.base {
            self.links.types.push(name);
        }
    }

    /// Passes the columns in the parentheses that open here, if any do, and
    /// gives their names. They can have types.
    pub(super) fn column_list(&mut self) -> Vec<String> {
        for mut item in self.cursor.entries().unwrap_or_default() {
            if item.ident().is_ok()
                && let Ok(ty) = item.data_type()
            {
                self.name_type(ty);
            }
        }

        self.cursor.names()
    }

    /// Reads the field after a value in parentheses or brackets, which is a
    /// column if the value is a row of something the query reads.
    pub(super) fn field(&mut self) {
        let of = self.cursor.row();

        self.cursor.at += 1;

        let Ok(name) = self.cursor.ident() else {
            return;
        };

        self.links.fields.push(name.clone());

        match of {
            Some(of) => self.refer(Reference {
                of: Some(of),
                ..Reference::value(name)
            }),
            None => self.links.words.push(name),
        }
    }

    /// Reads a name with what it is in, and what it is of by its place.
    pub(super) fn name(&mut self) {
        let start = self.cursor;
        let mut names = Vec::new();

        while let Ok(name) = self.cursor.ident() {
            names.push(name);

            if self.cursor.peek() != Some(&Token::Period)
                || !matches!(self.cursor.ahead(1), Some(Token::Word(_)))
            {
                break;
            }

            self.cursor.at += 1;
        }

        let Some(name) = names.pop() else {
            self.cursor.at = start.at + 1;

            return;
        };
        let of = names.pop();
        let within = names.pop();
        let whole = qualified(of, name);

        if self.top().relation {
            self.relation(whole, start.at);
        } else if self.cursor.peek() == Some(&Token::Period) {
            self.cursor.at += 2;

            if self.top().row && self.cursor.ends_item() && start.starts_item() {
                self.refer(Reference::all(Some(whole)));
            }
        } else if self.cursor.peek() == Some(&Token::LParen) {
            self.call(whole);
        } else if self.cursor.string_ahead() {
            self.cursor.at = start.at;
            self.cast();
        } else if start.is_value(&whole) && !self.is_other(start) {
            self.value(start, whole, within);
        }
    }

    /// Takes `name`, which starts at `start`, for a column. In `ORDER BY` of
    /// united queries it is always one they give.
    fn value(&mut self, start: Cursor<'_>, name: Qualified, within: Option<String>) {
        let top = self.top();
        let item = name.schema.is_none()
            && start.starts_item()
            && (self.cursor.ends_item() || self.cursor.is_any(&AFTER_ORDERED));
        let place = match top.part {
            Part::Ordered if item && top.united => return,
            Part::Ordered if item => Place::Ordered,
            Part::Grouped if item => Place::Grouped,
            _ => Place::Value,
        };

        self.refer(Reference {
            of: name.schema.map(|own| qualified(within, own)),
            place,
            ..Reference::value(name.name)
        });
    }

    /// Takes `name`, which parentheses follow, for a function, or for the
    /// column `b` of `t` in `b(t)`.
    fn call(&mut self, name: Qualified) {
        if let Some(of) = self.cursor.only_name()
            && name.schema.is_none()
            && !is_known_call(&name.name)
        {
            self.refer(Reference {
                of: Some(qualified(None, of)),
                place: Place::Call,
                ..Reference::value(name.name.clone())
            });
        }

        if !is_syntax(&name.name) {
            self.links.calls.push(name);
        }
    }

    /// Whether the name from `start` to here is of something other than a
    /// column: an argument, a collation, a window, a source to lock, or a word
    /// that only says something of the next.
    fn is_other(&self, start: Cursor<'_>) -> bool {
        let top = self.top();
        let next = self.cursor.peek();
        let function = start.function();
        let argument = matches!(next, Some(Token::RArrow | Token::Assignment));
        let window = self.cursor.is(&["AS"]) && self.cursor.ahead(1) == Some(&Token::LParen);
        let within_window =
            matches!(start.back(1), Some(Token::LParen)) && start.before().follows(&["OVER", "AS"]);
        let taken =
            self.cursor.is(&["FROM"]) && function.is_some_and(|own| is_any(own, &["EXTRACT"]));
        let handled = top.holds == Holds::Arguments
            && start.follows(&["ON"])
            && start.is_any(&["ERROR", "EMPTY"]);

        top.part == Part::Locked
            || argument
            || window
            || within_window
            || taken
            || start.is_first_word()
            || handled
            || PHRASES.iter().any(|words| start.is(words))
            || start.follows(&BEFORE_OTHERS)
            || start.follows(&["NOT"]) && start.before().follows(&["IS"])
    }
}

impl Cursor<'_> {
    /// The name of what is before the parenthesis right before here.
    pub(super) fn function(&self) -> Option<&str> {
        match (self.back(1), self.back(2)) {
            (Some(Token::LParen), Some(Token::Word(word))) => Some(&word.value),
            _ => None,
        }
    }

    /// Whether an item of a list starts here.
    fn starts_item(&self) -> bool {
        matches!(self.back(1), Some(Token::Comma | Token::LParen)) || self.follows(&["BY"])
    }

    /// Whether nothing more of an item of a list comes.
    fn ends_item(&self) -> bool {
        matches!(self.peek(), None | Some(Token::Comma | Token::RParen)) || self.ends_part()
    }

    /// Whether the parentheses that open here are only around a whole item of
    /// `part`, or several of `GROUP BY`.
    pub(super) fn is_item(mut self, part: Part) -> bool {
        let grouped = part == Part::Grouped;
        let starts = self.starts_item() || grouped && self.follows(&["ROLLUP", "CUBE", "SETS"]);
        let single = self.entries().is_some_and(|items| items.len() == 1);

        starts
            && (grouped || single)
            && self.skip_parens().is_ok()
            && (self.ends_item() || self.is_any(&AFTER_ORDERED))
    }

    /// The name that is all there is in the parentheses that open here.
    fn only_name(mut self) -> Option<String> {
        let mut inner = self.parens().ok()?;
        let name = inner.is_named_word().then(|| inner.ident().ok())?;

        name.filter(|_| inner.is_done())
    }

    /// The name in the parentheses that end before the field here, as in
    /// `(t).a` or `(t.*).a`, unless they are those of a call.
    pub(super) fn row(&self) -> Option<Qualified> {
        let whole = self.back(2) == Some(&Token::Mul) && self.back(3) == Some(&Token::Period);
        let last = if whole { 4 } else { 2 };
        let name = match self.back(last) {
            Some(Token::Word(_)) if self.back(1) == Some(&Token::RParen) => {
                let mut name = *self;

                name.at -= last;
                name.ident().ok()?
            }
            _ => return None,
        };
        let calls = matches!(
            self.back(last + 2),
            Some(Token::Word(word)) if word.quote_style.is_some() || !is_syntax(&word.value)
        );

        (self.back(last + 1) == Some(&Token::LParen) && !calls).then(|| qualified(None, name))
    }
}
