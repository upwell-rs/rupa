//! What a query or another expression names, read word by word.
//! [`clauses`](super::clauses) has the keywords, which tell what the words after
//! them are, [`references`](super::references) the names,
//! [`relations`](super::relations) what a query takes rows from, and
//! [`outputs`](super::outputs) the columns it gives.

use sqlparser::tokenizer::Token;

use super::relations::{Common, Pending};
use crate::fold::sql::cursor::Cursor;
use crate::fold::sql::mentions::strings;
use crate::fold::sql::objects::{Links, Output, Query, Scope, Seen};

/// What the words of a query are part of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Part {
    /// None of the others.
    #[default]
    Other,
    /// What it takes rows from.
    From,
    /// `ORDER BY` of a query or `DISTINCT ON`.
    Ordered,
    /// `GROUP BY`.
    Grouped,
    /// `FOR UPDATE` and the like, which name sources.
    Locked,
    /// The rows of `VALUES`.
    Rows,
    /// The columns that `JSON_TABLE` or `XMLTABLE` makes.
    Made,
}

/// What parentheses hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Holds {
    /// An expression, a list or a query.
    #[default]
    Any,
    /// The arguments of a call.
    Arguments,
    /// Joined relations, which are a query of their own if they have an alias.
    Joined(Option<usize>),
    /// The query at this position, in the place of a relation.
    Source(usize),
    /// The arguments of the function in the place of a relation whose name is
    /// this token.
    Function(usize),
    /// The query that `WITH` names, by its position among [`Reading::common`].
    Common(usize),
}

/// What the parentheses around a word are part of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    pub(super) holds: Holds,
    /// Whether they hold a query, whose `FROM` lists relations.
    pub(super) query: bool,
    pub(super) part: Part,
    /// Whether the name of a relation comes next.
    pub(super) relation: bool,
    /// Whether they are those of `CAST`, whose `AS` a type follows.
    pub(super) cast: bool,
    /// Whether they hold several queries as one, as `UNION` makes them.
    pub(super) united: bool,
    /// Whether `t.*` stands for columns in them, as in those of a row.
    pub(super) row: bool,
    /// The position of the query here.
    pub(super) at: usize,
    /// Its sources that a name here can be of.
    pub(super) seen: Seen,
    /// What a query that starts here can name of those around it.
    pub(super) outer: Option<Scope>,
    /// The position the first query that starts here gets, if it has one.
    pub(super) slot: Option<usize>,
    /// How the next relation is joined.
    pub(super) pending: Pending,
    /// How many of [`Reading::joined`] are from before.
    pub(super) joined_before: usize,
    /// How many of [`Reading::common`] are from before.
    pub(super) common_before: usize,
}

/// What was read so far.
pub(super) struct Reading<'a> {
    pub(super) cursor: Cursor<'a>,
    pub(super) links: Links,
    /// The parentheses around the next word, the innermost last.
    pub(super) frames: Vec<Frame>,
    /// The queries `WITH` names.
    pub(super) common: Vec<Common>,
    /// The first source of each relation or join that isn't joined yet.
    pub(super) joined: Vec<usize>,
    /// The tokens that name a column a query gives.
    pub(super) labels: Vec<usize>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            holds: Holds::Any,
            query: false,
            part: Part::Other,
            relation: false,
            cast: false,
            united: false,
            row: false,
            at: 0,
            seen: Seen::ALL,
            outer: None,
            slot: None,
            pending: Pending::On,
            joined_before: 0,
            common_before: 0,
        }
    }
}

impl Cursor<'_> {
    /// What the text from here to the end names. `own` is a name that stands
    /// for the query itself in it.
    pub(super) fn links(self, own: Option<&str>) -> Links {
        let mut links = Links::new();

        links.loose = strings(self.rest());
        links.queries.push(Query::default());

        let mut reading = Reading {
            cursor: self,
            links,
            frames: vec![Frame::default()],
            common: own.map(Common::own).into_iter().collect(),
            joined: Vec::new(),
            labels: Vec::new(),
        };

        while !reading.cursor.is_done() {
            reading.token();
        }

        reading.links
    }
}

impl Reading<'_> {
    pub(super) fn frame(&mut self) -> Option<&mut Frame> {
        self.frames.last_mut()
    }

    pub(super) fn top(&self) -> Frame {
        self.frames.last().copied().unwrap_or_default()
    }

    /// Adds a query that isn't read yet, and gives its position.
    pub(super) fn reserve(&mut self) -> usize {
        self.links.queries.push(Query::default());

        self.links.queries.len() - 1
    }

    /// Starts a query that gives `outputs`, and gives its position.
    pub(super) fn begin(&mut self, outputs: Option<Vec<Output>>) -> usize {
        let outer = self.top().outer;
        let slot = self.frame().and_then(|own| own.slot.take());
        let at = slot.unwrap_or_else(|| self.reserve());
        let query = &mut self.links.queries[at];

        query.outer = outer;
        query.outputs = outputs;

        at
    }

    /// The query that the next word is part of.
    pub(super) fn query(&mut self) -> &mut Query {
        let at = self.top().at;

        &mut self.links.queries[at]
    }

    /// The sources of the query here that were read so far.
    pub(super) fn so_far(&self) -> Seen {
        Seen::up_to(self.links.queries[self.top().at].sources.len())
    }

    fn token(&mut self) {
        let Some(token) = self.cursor.peek() else {
            return;
        };

        match token {
            Token::Word(_) => return self.word(),
            Token::Period => return self.field(),
            Token::LParen => return self.open(),
            Token::RParen => return self.close(),
            Token::Comma => self.next_source(),
            Token::DoubleColon => {
                self.cursor.at += 1;

                return self.cast();
            }
            _ => {}
        }

        self.cursor.at += 1;
    }

    fn word(&mut self) {
        let qualified = self.cursor.ahead(1) == Some(&Token::Period);
        let made = self.top().part == Part::Made;

        if self.labels.contains(&self.cursor.at) {
            self.cursor.at += 1;
        } else if !(made && self.made_column()
            || !qualified && (self.keyword() || self.common_table()))
        {
            self.name();
        }
    }

    /// Enters the parentheses that open here.
    fn open(&mut self) {
        let mut inner = self.cursor;

        inner.at += 1;

        let holds = if !self.top().relation {
            if self.cursor.is_called() && !(self.cursor.takes_query() && inner.holds_query()) {
                Holds::Arguments
            } else {
                Holds::Any
            }
        } else if inner.holds_query() {
            Holds::Source(self.reserve())
        } else {
            Holds::Joined(self.cursor.is_join_named().then(|| self.reserve()))
        };

        self.enter(holds);
    }

    /// Enters the parentheses that open here, which hold `holds`. A query in
    /// the place of a relation can only name the columns of the others after
    /// `LATERAL`.
    pub(super) fn enter(&mut self, holds: Holds) {
        let top = self.top();
        let so_far = self.so_far();
        let mut seen = top.seen;
        let mut outer = Some(Scope { at: top.at, seen });
        let mut slot = None;
        let mut at = top.at;

        match holds {
            Holds::Source(_) if self.cursor.follows(&["LATERAL"]) => {
                outer = Some(Scope { at, seen: so_far });
            }
            Holds::Source(_) | Holds::Common(_) | Holds::Joined(_) => outer = top.outer,
            Holds::Function(_) => {
                seen = so_far;
                outer = Some(Scope { at, seen });
            }
            Holds::Any if !top.query || self.cursor.is_united() => outer = top.outer,
            Holds::Any | Holds::Arguments => {}
        }

        match holds {
            Holds::Source(own) => slot = Some(own),
            Holds::Common(own) => slot = self.common[own].query,
            Holds::Joined(Some(own)) => {
                let query = &mut self.links.queries[own];

                query.outer = Some(Scope { at, seen: so_far });
                query.outputs = Some(vec![Output::All(None)]);
                at = own;
            }
            Holds::Any => slot = self.frame().and_then(|own| own.slot.take()),
            _ => {}
        }

        let joins = matches!(holds, Holds::Joined(_));
        let part = if joins { Part::From } else { self.inner_part() };
        let next = Frame {
            holds,
            query: joins,
            part,
            relation: joins,
            cast: self.cursor.follows(&["CAST"]),
            row: top.part == Part::Rows || self.cursor.is_row(),
            at,
            seen,
            outer,
            slot,
            joined_before: self.joined.len(),
            common_before: self.common.len(),
            ..Frame::default()
        };

        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        self.frames.push(next);
        self.cursor.at += 1;
    }

    /// The part of the query that the parentheses here are, as far as a column
    /// it gives can still be meant in them.
    fn inner_part(&self) -> Part {
        let top = self.top();

        if self.cursor.is_distinct_on() {
            return Part::Ordered;
        }

        match top.part {
            Part::Made if self.cursor.follows(&["COLUMNS"]) => Part::Made,
            Part::Ordered | Part::Grouped if self.cursor.is_item(top.part) => top.part,
            _ => Part::Other,
        }
    }

    /// Leaves the parentheses that close here.
    fn close(&mut self) {
        self.cursor.at += 1;

        if self.frames.len() < 2 {
            return;
        }

        let Some(own) = self.frames.pop() else {
            return;
        };

        self.joined
            .truncate(own.joined_before + usize::from(own.holds == Holds::Joined(None)));
        self.common.truncate(own.common_before);

        match own.holds {
            Holds::Any => self.continued(own),
            Holds::Arguments => {}
            Holds::Common(at) => self.named_query(at),
            Holds::Joined(_) | Holds::Source(_) | Holds::Function(_) => self.source(own),
        }
    }

    /// Goes on with the query of `inner`, the parentheses right before here, if
    /// `ORDER BY` follows them or others around them, which is of that query
    /// then.
    fn continued(&mut self, inner: Frame) {
        let closes = self.cursor.peek() == Some(&Token::RParen);
        let goes_on = inner.query && (closes || self.cursor.is(&["ORDER", "BY"]));

        if let Some(own) = self
            .frames
            .last_mut()
            .filter(|own| goes_on && !own.query && own.holds != Holds::Arguments)
        {
            own.query = true;
            own.at = inner.at;
            own.united |= inner.united;
        }
    }
}
