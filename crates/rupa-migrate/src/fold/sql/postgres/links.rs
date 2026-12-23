//! What a query or another expression names, read word by word.
//! [`clauses`](super::clauses) has the keywords, which tell what the words after
//! them are, and [`references`](super::references) the names.

use sqlparser::tokenizer::Token;

use crate::fold::expression::is_any;
use crate::fold::sql::cursor::Cursor;
use crate::fold::sql::objects::{Links, Query, Reference, Source};

/// What the words of a query are part of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Part {
    /// None of the others.
    #[default]
    Other,
    /// The columns it gives.
    Selected,
    /// What it takes rows from.
    From,
    /// `ORDER BY`, where a name can be of a column it gives.
    Ordered,
}

/// What the parentheses around a word are part of.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Frame {
    /// Whether they hold a query, whose `FROM` lists relations.
    pub(super) query: bool,
    pub(super) part: Part,
    /// Whether the name of a relation comes next.
    pub(super) relation: bool,
    /// Whether they are those of `CAST`, whose `AS` a type follows.
    pub(super) cast: bool,
    /// Whether they hold several queries as one, as `UNION` makes them.
    pub(super) united: bool,
    /// The position of the query here.
    pub(super) at: usize,
    /// That of the query around it whose columns it can name, if any.
    pub(super) outer: Option<usize>,
}

/// What was read so far.
pub(super) struct Reading<'a> {
    pub(super) cursor: Cursor<'a>,
    pub(super) links: Links,
    /// The parentheses around the next word, the innermost last.
    pub(super) frames: Vec<Frame>,
    /// The names `WITH` gives to queries.
    pub(super) common: Vec<String>,
    /// The names each query gives to its columns.
    pub(super) outputs: Vec<Vec<String>>,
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
            outputs: Vec::new(),
        };

        reading.begin(None);

        while !reading.cursor.is_done() {
            reading.token();
        }

        reading.links
    }
}

impl Links {
    /// Adds what `other` names, whose queries can also name the columns of the
    /// query at `outer`.
    pub(super) fn extend(&mut self, other: Self, outer: Option<usize>) {
        let before = self.queries.len();

        self.queries
            .extend(other.queries.into_iter().map(|own| Query {
                outer: own.outer.map(|at| at + before).or(outer),
                ..own
            }));
        self.reads.extend(other.reads);
        self.types.extend(other.types);
        self.calls.extend(other.calls);
        self.words.extend(other.words);
        self.fields.extend(other.fields);
        self.loose.extend(other.loose);
        self.every |= other.every;
        self.grouped |= other.grouped;
        self.unsure |= other.unsure;
    }
}

impl Reading<'_> {
    pub(super) fn frame(&mut self) -> Option<&mut Frame> {
        self.frames.last_mut()
    }

    pub(super) fn top(&self) -> Frame {
        self.frames.last().copied().unwrap_or_default()
    }

    /// Adds a query that can name the columns of the one at `outer`, and gives
    /// its position.
    pub(super) fn begin(&mut self, outer: Option<usize>) -> usize {
        self.links.queries.push(Query {
            outer,
            ..Query::default()
        });
        self.outputs.push(Vec::new());

        self.links.queries.len() - 1
    }

    /// The query that the next word is part of.
    pub(super) fn query(&mut self) -> &mut Query {
        let at = self.top().at;

        &mut self.links.queries[at]
    }

    /// Whether the token before the next is one of the keywords `words`.
    pub(super) fn follows(&self, words: &[&str]) -> bool {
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
            Token::Period => return self.field(),
            Token::LParen => self.open(),
            Token::RParen => {
                if self.frames.len() > 1 {
                    self.frames.pop();
                }
            }
            Token::Comma => {
                if let Some(frame) = self.frame() {
                    frame.relation = frame.part == Part::From;
                }
            }
            Token::DoubleColon => {
                self.cursor.at += 1;

                return self.cast();
            }
            Token::Mul if self.is_all() => self.refer(Reference::all(None)),
            _ if self.string() => return,
            _ => {}
        }

        self.cursor.at += 1;
    }

    /// Whether the `*` that comes next stands for columns: it is the first of
    /// its item.
    fn is_all(&self) -> bool {
        let distinct = self.cursor.back(1) == Some(&Token::RParen) && !self.cursor.is_alias();

        self.lists()
            && (distinct
                || self.cursor.back(1) == Some(&Token::Comma)
                || self.follows(&["SELECT", "DISTINCT", "ALL"]))
    }

    /// Whether the columns a query gives are listed here.
    pub(super) fn lists(&self) -> bool {
        self.top().part == Part::Selected
    }

    /// Enters the parentheses that open here. A query in the place of a
    /// relation can only name the columns of the others after `LATERAL`.
    fn open(&mut self) {
        let top = self.top();
        let cast = self.follows(&["CAST"]);
        let mut inner = self.cursor;

        inner.at += 1;

        let listed = top.relation;
        let nested = listed && inner.starts_query();
        let apart = listed && !self.follows(&["LATERAL"]);

        if nested {
            self.query().sources.push(Source::opaque(String::new()));
        }

        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        self.frames.push(Frame {
            query: listed,
            part: if listed { Part::From } else { Part::Other },
            relation: top.relation,
            cast,
            united: false,
            at: top.at,
            outer: if apart { top.outer } else { Some(top.at) },
        });
    }

    fn word(&mut self) {
        let qualified = self.cursor.ahead(1) == Some(&Token::Period);

        if !qualified && self.keyword() {
            return;
        }

        if !self.top().relation && self.cursor.is_common_table() {
            let mut named = self.cursor;

            self.common.extend(named.ident());
            self.pass_name();

            return;
        }

        self.name();
    }
}
