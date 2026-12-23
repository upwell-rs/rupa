//! What a name in a query is of by its place: a relation, a function, a type,
//! or a column of one of the relations the query reads.

use sqlparser::tokenizer::Token;

use super::clauses::AFTER_FROM;
use super::links::{Part, Reading};
use super::queries::{is_known_call, is_syntax};
use super::words::OPERATORS;
use crate::fold::expression::is_any;
use crate::fold::names::Qualified;
use crate::fold::sql::change::BaseType;
use crate::fold::sql::cursor::{Cursor, qualified};
use crate::fold::sql::mentions::{is_registered, parts, takes_names};
use crate::fold::sql::objects::{Reference, Source};

/// Words before a name that is no column: a collation or a window.
const BEFORE_OTHERS: [&str; 3] = ["COLLATE", "OVER", "WINDOW"];

/// What can follow a whole item of `ORDER BY`.
const AFTER_ORDERED: [&str; 4] = ["ASC", "DESC", "NULLS", "USING"];

/// The name a query has for something, and those of its columns.
struct Alias {
    name: String,
    columns: Vec<String>,
}

impl Reading<'_> {
    /// Adds a column the query here names.
    pub(super) fn refer(&mut self, own: Reference) {
        match &own.column {
            Some(name) => self.links.words.push(name.clone()),
            None => self.links.every = true,
        }

        self.query().named.push(own);
    }

    /// Passes a string if one comes next, which may name something if it is
    /// taken for the name of a relation.
    pub(super) fn string(&mut self) -> bool {
        let start = self.cursor;
        let Ok(text) = self.cursor.string() else {
            return false;
        };
        let registered = |word: Option<&str>| word.is_some_and(is_registered);
        let argument = start.function().is_some_and(takes_names);
        let cast = self.cursor.peek() == Some(&Token::DoubleColon)
            && registered(self.cursor.word_ahead(1));
        let cast_to = self.cursor.is(&["AS"]) && registered(self.cursor.word_ahead(1));

        if argument || cast || cast_to {
            self.links.loose.extend(
                parts(&text)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned),
            );
        }

        true
    }

    /// Reads the type something is cast to.
    pub(super) fn cast(&mut self) {
        let mut ahead = self.cursor;

        match ahead.data_type() {
            Ok(ty) => {
                self.cursor = ahead;

                if let BaseType::Named { name, .. } = ty.base {
                    self.links.types.push(name);
                }
            }
            Err(_) => self.cursor.at += 1,
        }
    }

    /// Reads the field after a value in parentheses or brackets, which is a
    /// column if the value is a row of something the query reads.
    pub(super) fn field(&mut self) {
        let of = self.cursor.row();

        self.cursor.at += 1;

        if self.cursor.eat_token(&Token::Mul) {
            if self.lists() {
                self.refer(Reference::all(of));
            }

            return;
        }

        let Ok(name) = self.cursor.ident() else {
            return;
        };

        self.links.fields.push(name.clone());

        match of {
            Some(of) => self.refer(Reference {
                of: Some(of),
                column: Some(name),
            }),
            None => self.links.words.push(name),
        }
    }

    /// Passes a name something gets here, and those of its columns.
    pub(super) fn pass_name(&mut self) {
        self.cursor.at += 1;

        if self.cursor.skip_parens().is_err() {
            self.cursor.at = self.cursor.end;
        }
    }

    /// Reads the name of a column the query gives, or that of a function or
    /// query it takes rows from.
    pub(super) fn pass_alias(&mut self) {
        let mut named = self.cursor;
        let name = named.ident().ok();
        let top = self.top();

        match name {
            Some(name) if top.part == Part::Selected => self.outputs[top.at].push(name),
            Some(name) if top.part == Part::From => {
                self.query().sources.push(Source::opaque(name));
            }
            _ => {}
        }

        self.pass_name();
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
        let calls = self.cursor.peek() == Some(&Token::LParen);

        if self.top().relation {
            return self.relation(whole, calls);
        }

        let known = calls && is_known_call(&whole.name);

        if start.is_alias() && start.is_named_word() && !known {
            self.cursor.at = start.at;

            return self.pass_alias();
        }

        if self.cursor.peek() == Some(&Token::Period) && self.cursor.ahead(1) == Some(&Token::Mul) {
            self.cursor.at += 2;

            if self.lists() {
                self.refer(Reference::all(Some(whole)));
            }
        } else if calls {
            if !is_syntax(&whole.name) {
                self.links.calls.push(whole);
            }
        } else if self.cursor.string_ahead() {
            self.cursor.at = start.at;
            self.cast();
        } else if !start.is_value(&whole) {
            if self.lists() && start.is_named_word() && self.cursor.is_item_end() {
                self.pass_output(whole.name);
            }
        } else if !self.is_other(start, &whole) {
            self.refer(Reference {
                of: whole.schema.map(|own| qualified(within, own)),
                column: Some(whole.name),
            });
        }
    }

    /// Keeps `name` as that of a column the query gives.
    fn pass_output(&mut self, name: String) {
        let at = self.top().at;

        self.outputs[at].push(name);
    }

    /// Whether `name`, which was read from `start` on, is of something other
    /// than a column of what the query reads: an argument, a collation, a
    /// window, what `EXTRACT` takes out, or in `ORDER BY` a column the query
    /// gives.
    fn is_other(&self, start: Cursor<'_>, name: &Qualified) -> bool {
        let top = self.top();
        let next = self.cursor.peek();
        let follows = |words: &[&str]| {
            matches!(
                start.back(1),
                Some(Token::Word(word)) if word.quote_style.is_none() && is_any(&word.value, words)
            )
        };
        let argument = matches!(next, Some(Token::RArrow | Token::Assignment));
        let window = self.cursor.is(&["AS"]) && self.cursor.ahead(1) == Some(&Token::LParen);
        let taken = self.cursor.is(&["FROM"])
            && start
                .function()
                .is_some_and(|name| is_any(name, &["EXTRACT"]));
        let ordered = top.part == Part::Ordered
            && name.schema.is_none()
            && (follows(&["BY"]) || start.back(1) == Some(&Token::Comma))
            && (self.cursor.is_item_end() || self.cursor.is_any(&AFTER_ORDERED))
            && (top.united || self.outputs[top.at].contains(&name.name));

        argument || window || taken || ordered || follows(&BEFORE_OTHERS)
    }

    /// Takes `name` where a relation goes, with its alias.
    fn relation(&mut self, name: Qualified, calls: bool) {
        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        if calls {
            self.query().sources.push(Source::opaque(name.name.clone()));
            self.links.calls.push(name);

            return;
        }

        let common = name.schema.is_none() && self.common.contains(&name.name);
        let mut source = if common {
            Source::opaque(name.name.clone())
        } else {
            Source::relation(name.clone())
        };

        if let Some(alias) = self.alias() {
            self.links.every |= !alias.columns.is_empty();
            source.alias = alias.name;
            source.columns = alias.columns;
        }

        self.query().sources.push(source);

        if common {
            self.links.loose.push(name.name);
        } else {
            self.links.reads.push(name);
        }
    }

    /// Reads the alias of a relation, if it has one.
    fn alias(&mut self) -> Option<Alias> {
        let said = self.cursor.eat(&["AS"]);
        let bare = self.cursor.is_named_word() && !self.cursor.is_any(&OPERATORS);

        if !said && !bare {
            return None;
        }

        let name = self.cursor.ident().ok()?;
        let columns = self.cursor.parens().and_then(Cursor::items);

        Some(Alias {
            name,
            columns: columns
                .into_iter()
                .flatten()
                .filter_map(|mut item| item.ident().ok())
                .collect(),
        })
    }
}

impl Cursor<'_> {
    /// The name of what is before the parenthesis right before here.
    fn function(&self) -> Option<&str> {
        match (self.back(1), self.back(2)) {
            (Some(Token::LParen), Some(Token::Word(word))) => Some(&word.value),
            _ => None,
        }
    }

    /// Whether nothing more of an item of a list comes.
    fn is_item_end(&self) -> bool {
        matches!(self.peek(), None | Some(Token::Comma | Token::RParen))
            || self.is_any(&AFTER_FROM)
            || self.is(&["FROM"])
    }

    /// The name in the parentheses that end before the field here, as in
    /// `(t).a` or `(t.*).a`, unless they are those of a call.
    fn row(&self) -> Option<Qualified> {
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
