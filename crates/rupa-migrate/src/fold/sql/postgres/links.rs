//! What a query, a body in SQL or another expression names, read word by word.

use sqlparser::tokenizer::Token;

use super::queries::{is_known_call, is_syntax};
use super::words::{OPERATORS, starts_with};
use crate::fold::expression::is_any;
use crate::fold::names::Qualified;
use crate::fold::sql::change::BaseType;
use crate::fold::sql::cursor::{Cursor, qualified};
use crate::fold::sql::mentions::parts;
use crate::fold::sql::objects::Links;

/// Keywords that end the list of relations a query reads.
const AFTER_FROM: [&str; 14] = [
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "FOR",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "WINDOW",
    "RETURNING",
    "SET",
];

/// Functions that take the name of a sequence in a string.
const OF_SEQUENCES: [&str; 3] = ["nextval", "currval", "setval"];

/// What the parentheses around a word are part of.
#[derive(Debug, Clone, Copy, Default)]
struct Frame {
    /// A query, whose `FROM` lists relations.
    query: bool,
    /// The list of relations of one.
    from: bool,
    /// The place of a relation in that list.
    relation: bool,
    /// `CAST`, whose `AS` a type follows.
    cast: bool,
}

/// What was read so far.
struct Reading<'a> {
    cursor: Cursor<'a>,
    links: Links,
    /// The parentheses around the next word, the innermost last.
    frames: Vec<Frame>,
    /// The names `WITH` gives to queries.
    common: Vec<String>,
    queries: usize,
}

impl Cursor<'_> {
    /// What the text from here to the end names. `own` is a name that stands
    /// for the query itself in it.
    pub(super) fn links(self, own: Option<&str>) -> Links {
        let mut reading = Reading {
            cursor: self,
            links: Links::new(),
            frames: vec![Frame::default()],
            common: own.map(str::to_owned).into_iter().collect(),
            queries: 0,
        };

        while !reading.cursor.is_done() {
            reading.token();
        }

        reading.links.nested = reading.queries > 1;

        reading.links
    }
}

impl Links {
    /// Adds what `other` names.
    pub(super) fn extend(&mut self, other: Self) {
        self.reads.extend(other.reads);
        self.types.extend(other.types);
        self.calls.extend(other.calls);
        self.columns.extend(other.columns);
        self.loose.extend(other.loose);
        self.every |= other.every;
        self.grouped |= other.grouped;
        self.nested |= other.nested;
        self.unsure |= other.unsure;
    }
}

impl Reading<'_> {
    fn frame(&mut self) -> Option<&mut Frame> {
        self.frames.last_mut()
    }

    fn top(&self) -> Frame {
        self.frames.last().copied().unwrap_or_default()
    }

    /// Whether the token before the next is one of the keywords `words`.
    fn follows(&self, words: &[&str]) -> bool {
        matches!(
            self.cursor.back(1),
            Some(Token::Word(word)) if word.quote_style.is_none() && is_any(&word.value, words)
        )
    }

    fn token(&mut self) {
        let Some(token) = self.cursor.peek() else {
            return;
        };

        match token {
            Token::Word(_) => return self.word(),
            Token::LParen => self.open(),
            Token::RParen => {
                if self.frames.len() > 1 {
                    self.frames.pop();
                }
            }
            Token::Comma => {
                if let Some(frame) = self.frame() {
                    frame.relation = frame.from;
                }
            }
            Token::SemiColon => self.frames = vec![Frame::default()],
            Token::DoubleColon => {
                self.cursor.at += 1;

                return self.cast();
            }
            Token::Mul => {
                let top = self.top();
                let listed = matches!(self.cursor.back(1), Some(Token::Comma | Token::Period))
                    || self.follows(&["SELECT", "DISTINCT", "ALL"]);

                self.links.every |= top.query && !top.from && listed;
            }
            _ if self.string() => return,
            _ => {}
        }

        self.cursor.at += 1;
    }

    /// Enters the parentheses that open here.
    fn open(&mut self) {
        let top = self.top();
        let cast = self.follows(&["CAST"]);

        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        self.frames.push(Frame {
            query: top.relation,
            from: top.relation,
            relation: top.relation,
            cast,
        });
    }

    /// Passes a string if one comes next, which may name something if it is
    /// taken for the name of a relation.
    fn string(&mut self) -> bool {
        let start = self.cursor;
        let Ok(text) = self.cursor.string() else {
            return false;
        };
        let registered = |word: Option<&str>| word.is_some_and(|word| starts_with(word, "reg"));
        let argument = matches!(start.back(1), Some(Token::LParen))
            && matches!(
                start.back(2),
                Some(Token::Word(word))
                    if is_any(&word.value, &OF_SEQUENCES) || starts_with(&word.value, "pg_")
            );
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
    fn cast(&mut self) {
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

    fn word(&mut self) {
        let qualified = self.cursor.ahead(1) == Some(&Token::Period);

        if !qualified && self.keyword() {
            return;
        }

        if !self.top().relation && self.cursor.is_common_table() {
            let mut named = self.cursor;

            self.common.extend(named.ident());
            self.pass_alias();

            return;
        }

        self.name();
    }

    /// Passes the keyword that comes next, if it is one that tells what the
    /// words after it are.
    fn keyword(&mut self) -> bool {
        let top = self.top();
        let frame = if self.cursor.is(&["SELECT"]) {
            self.queries += 1;

            Frame {
                query: true,
                from: false,
                relation: false,
                ..top
            }
        } else if self.cursor.is(&["FROM"]) {
            let compares = self.follows(&["DISTINCT"])
                && matches!(
                    self.cursor.back(2),
                    Some(Token::Word(word)) if is_any(&word.value, &["IS", "NOT"])
                );
            let lists = (top.query && !compares) || self.follows(&["DELETE"]);

            Frame {
                query: top.query || lists,
                from: top.from || lists,
                relation: lists,
                ..top
            }
        } else if self.cursor.is(&["JOIN"]) {
            Frame {
                relation: top.from,
                ..top
            }
        } else if self.cursor.is_any(&["TABLE", "INTO"])
            || (self.cursor.is(&["UPDATE"]) && !self.follows(&["FOR", "DO", "KEY"]))
        {
            Frame {
                relation: true,
                ..top
            }
        } else if self.cursor.is_any(&AFTER_FROM) {
            self.links.grouped |= self.cursor.is(&["GROUP"]);

            Frame {
                from: false,
                relation: false,
                ..top
            }
        } else if self.cursor.is(&["AS"]) {
            self.cursor.at += 1;

            if top.cast {
                self.cast();
            } else if matches!(self.cursor.peek(), Some(Token::Word(_)))
                && !self.cursor.is_any(&["NOT", "MATERIALIZED"])
            {
                self.pass_alias();
            }

            return true;
        } else if self.cursor.is_any(&["ONLY", "LATERAL"]) {
            top
        } else {
            return false;
        };

        if let Some(own) = self.frame() {
            *own = frame;
        }

        self.cursor.at += 1;

        true
    }

    /// Passes a name something gets here, and those of its columns.
    fn pass_alias(&mut self) {
        self.cursor.at += 1;

        if self.cursor.skip_parens().is_err() {
            self.cursor.at = self.cursor.end;
        }
    }

    /// Reads a name with what it is in, and what it is of by its place.
    fn name(&mut self) {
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
        let whole = qualified(names.pop(), name);
        let calls = self.cursor.peek() == Some(&Token::LParen);

        if self.top().relation {
            return self.relation(whole, calls);
        }

        let known = calls && is_known_call(&whole.name);

        if start.is_alias() && start.is_named_word() && !known {
            self.cursor.at = start.at;

            return self.pass_alias();
        }

        if calls {
            if !is_syntax(&whole.name) {
                self.links.calls.push(whole);
            }
        } else if self.cursor.string_ahead() {
            self.cursor.at = start.at;
            self.cast();
        } else if self.cursor.peek() != Some(&Token::Period) && start.is_value(&whole) {
            self.links.columns.push(whole.name);
        }
    }

    /// Takes `name` where a relation goes, and passes its alias.
    fn relation(&mut self, name: Qualified, calls: bool) {
        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        if calls {
            self.links.calls.push(name);

            return;
        }

        if name.schema.is_none() && self.common.contains(&name.name) {
            self.links.loose.push(name.name);
        } else {
            self.links.reads.push(name);
        }

        if self.cursor.is_named_word() && !self.cursor.is_any(&OPERATORS) {
            self.pass_alias();
        }
    }
}
