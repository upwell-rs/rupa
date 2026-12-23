//! What a query takes rows from: relations, functions and queries, how they
//! are joined, and the queries `WITH` names.

use sqlparser::tokenizer::Token;

use super::links::{Frame, Holds, Part, Reading};
use super::words::OPERATORS;
use crate::fold::names::Qualified;
use crate::fold::sql::cursor::Cursor;
use crate::fold::sql::objects::{Natural, Origin, Output, Reference, Seen, Source};

/// How the next relation is joined to those before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Pending {
    /// By `ON` or `USING`, which come later.
    #[default]
    On,
    Cross,
    Natural,
}

/// A query `WITH` names.
#[derive(Debug, Clone)]
pub(super) struct Common {
    name: String,
    /// The token that names it.
    at: usize,
    /// Its position; `None` for the recursive view around everything.
    pub(super) query: Option<usize>,
    /// Whether what comes next can read it: without `RECURSIVE` its own query
    /// and those before it can't.
    ready: bool,
}

/// The name a query has for something, and those of its columns.
#[derive(Default)]
struct Alias {
    name: Option<String>,
    columns: Vec<String>,
    /// Whether the columns have types, so that there are no others.
    typed: bool,
}

impl Common {
    /// The recursive view `name`.
    pub(super) fn own(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            at: usize::MAX,
            query: None,
            ready: true,
        }
    }
}

impl Reading<'_> {
    /// Passes a comma, after which another relation comes if they are listed
    /// here.
    pub(super) fn next_source(&mut self) {
        let before = self.top().joined_before;

        if let Some(frame) = self.frame().filter(|own| own.part == Part::From) {
            frame.relation = true;
            frame.pending = Pending::On;
            self.joined.truncate(before);
        }
    }

    /// Takes `name`, which starts at the token `at`, where a relation goes,
    /// with its alias.
    pub(super) fn relation(&mut self, name: Qualified, at: usize) {
        if self.cursor.peek() == Some(&Token::LParen) {
            self.links.calls.push(name);

            return self.enter(Holds::Function(at));
        }

        if name.schema.is_none() && self.cursor.at == at + 1 && self.cursor.is_rows_from(at) {
            self.cursor.at += 1;

            return self.enter(Holds::Function(at));
        }

        if let Some(frame) = self.frame() {
            frame.relation = false;
        }

        let alias = self.alias();
        let common = self
            .common
            .iter()
            .rev()
            .filter(|_| name.schema.is_none())
            .find(|own| own.ready && own.name == name.name);
        let (called, origin) = match common.map(|own| own.query) {
            Some(Some(query)) => (alias.name.unwrap_or(name.name), Origin::Query(query)),
            Some(None) => {
                let called = alias.name.unwrap_or_else(|| name.name.clone());

                self.links.loose.push(name.name);

                (called, Origin::Unknown)
            }
            None => {
                let called = alias.name.unwrap_or_else(|| name.name.clone());

                self.links.reads.push(name.clone());

                (called, Origin::Relation(name))
            }
        };

        self.add(Source {
            alias: called,
            origin,
            columns: alias.columns,
        });
    }

    /// Takes what the parentheses `own` before here hold as a source, with its
    /// alias.
    pub(super) fn source(&mut self, own: Frame) {
        let ordinal = self.cursor.eat(&["WITH", "ORDINALITY"]);
        let alias = self.alias();
        let origin = match own.holds {
            Holds::Source(query) => Origin::Query(query),
            Holds::Joined(Some(query)) => Origin::Join(query),
            Holds::Joined(None) => return self.join(own.joined_before),
            _ if alias.typed && !ordinal => Origin::Listed,
            _ => Origin::Unknown,
        };
        let name = alias.name.or_else(|| match own.holds {
            Holds::Function(at) => self.cursor.placed(at).ident().ok(),
            _ => None,
        });

        self.add(Source {
            alias: name.unwrap_or_default(),
            origin,
            columns: alias.columns,
        });
    }

    fn add(&mut self, source: Source) {
        let at = self.so_far().to;

        self.links.every |= !source.columns.is_empty();
        self.query().sources.push(source);
        self.joined.push(at);
        self.join(self.joined.len() - 1);
    }

    /// Joins the sources from the one that `at` tells of [`Self::joined`] to
    /// those before them, unless a condition has yet to come.
    fn join(&mut self, at: usize) {
        let to = self.so_far().to;
        let pending = self.frame().map(|own| std::mem::take(&mut own.pending));

        self.joined.truncate(at + 1);

        if pending == Some(Pending::On) || at <= self.top().joined_before {
            return;
        }

        let Some(middle) = self.joined.pop() else {
            return;
        };

        if let Some(&from) = self
            .joined
            .last()
            .filter(|_| pending == Some(Pending::Natural))
        {
            self.links.every = true;
            self.query().natural.push(Natural {
                seen: Seen { from, to },
                middle,
            });
        }
    }

    /// Joins the last two relations by the condition that comes next, and gives
    /// what that can name: those two.
    pub(super) fn join_last(&mut self) -> Seen {
        if self.joined.len() > self.top().joined_before + 1 {
            self.joined.pop();
        }

        Seen {
            from: self.joined.last().copied().unwrap_or_default(),
            ..self.so_far()
        }
    }

    /// Reads the columns in the parentheses after `USING`, and the alias those
    /// can have.
    pub(super) fn join_columns(&mut self) {
        let columns = self.cursor.names();

        for name in &columns {
            self.refer(Reference::value(name.clone()));
        }

        if self.cursor.eat(&["AS"])
            && let Ok(alias) = self.cursor.ident()
        {
            self.query().sources.push(Source {
                alias,
                origin: Origin::Listed,
                columns: columns.clone(),
            });
        }

        self.query().joined.extend(columns);
    }

    /// Reads the alias of a relation, if it has one.
    fn alias(&mut self) -> Alias {
        self.cursor.eat_token(&Token::Mul);

        let said = self.cursor.eat(&["AS"]);
        let bare = self.cursor.is_named_word() && !self.cursor.is_any(&OPERATORS);
        let name = if bare || said && matches!(self.cursor.peek(), Some(Token::Word(_))) {
            self.cursor.ident().ok()
        } else {
            None
        };

        if name.is_none() && !said {
            return Alias::default();
        }

        let typed = |own: &Cursor<'_>| own.ahead(1).is_some();
        let list = self.cursor;

        Alias {
            name,
            typed: list.entries().is_some_and(|items| items.iter().any(typed)),
            columns: self.column_list(),
        }
    }

    /// Reads which queries `WITH` names, if it comes next, and stays before the
    /// first.
    pub(super) fn with(&mut self) -> bool {
        let mut ahead = self.cursor;

        if !ahead.eat(&["WITH"]) {
            return false;
        }

        let ready = ahead.eat(&["RECURSIVE"]);

        if !ahead.is_common_table() {
            return false;
        }

        self.cursor = ahead;

        while ahead.is_common_table() {
            let at = ahead.at;
            let query = self.reserve();

            if let Ok(name) = ahead.ident() {
                self.common.push(Common {
                    name,
                    at,
                    query: Some(query),
                    ready,
                });
            }

            self.links.queries[query].columns = ahead.names();
            ahead.pass_as();

            if ahead.skip_parens().is_err() {
                break;
            }

            ahead.recursion();

            if !ahead.eat_token(&Token::Comma) {
                break;
            }
        }

        true
    }

    /// Enters the query `WITH` names here, if it does.
    pub(super) fn common_table(&mut self) -> bool {
        let here = self.cursor.at;
        let Some(at) = self.common.iter().position(|own| own.at == here) else {
            return false;
        };

        self.cursor.at += 1;
        self.cursor.names();
        self.cursor.pass_as();
        self.enter(Holds::Common(at));

        true
    }

    /// Ends the query that `WITH` names, the one at `at` of [`Self::common`].
    pub(super) fn named_query(&mut self, at: usize) {
        let added = self.cursor.recursion();
        let own = &mut self.common[at];

        own.ready = true;

        if let Some(outputs) = own
            .query
            .and_then(|query| self.links.queries[query].outputs.as_mut())
        {
            outputs.extend(added.into_iter().map(Output::Named));
        }
    }
}

impl<'a> Cursor<'a> {
    /// The cursor at the token `at`.
    fn placed(&self, at: usize) -> Self {
        Self { at, ..*self }
    }

    /// Whether the word at `at`, which ends here, starts `ROWS FROM (`.
    fn is_rows_from(&self, at: usize) -> bool {
        self.placed(at).is(&["ROWS", "FROM"]) && self.ahead(1) == Some(&Token::LParen)
    }

    /// The items in the parentheses that open here, if any do.
    pub(super) fn entries(mut self) -> Option<Vec<Self>> {
        self.parens().and_then(Self::items).ok()
    }

    /// Passes the parentheses that open here, if any do, and gives the names
    /// its items start with.
    pub(super) fn names(&mut self) -> Vec<String> {
        let items = self.entries().unwrap_or_default();

        if self.skip_parens().is_err() {
            self.at = self.end;
        }

        items
            .into_iter()
            .filter_map(|mut item| item.ident().ok())
            .collect()
    }

    /// Passes `AS [[NOT] MATERIALIZED]`.
    fn pass_as(&mut self) {
        self.eat(&["AS"]);
        self.eat(&["NOT"]);
        self.eat(&["MATERIALIZED"]);
    }

    /// Passes `SEARCH` and `CYCLE` after a recursive query, and gives the
    /// columns they add to it.
    fn recursion(&mut self) -> Vec<String> {
        let mut added = Vec::new();

        while self.is_any(&["SEARCH", "CYCLE"]) {
            let ends: &[&str] = if self.eat(&["CYCLE"]) {
                &["SET", "USING"]
            } else {
                &["SET"]
            };

            for end in ends {
                while !self.is_done() && !self.eat(&[end]) {
                    self.at += 1;
                }

                added.extend(self.ident());
            }
        }

        added
    }

    /// Whether the relations joined in the parentheses that open here have an
    /// alias.
    pub(super) fn is_join_named(mut self) -> bool {
        self.skip_parens().is_ok() && (self.is(&["AS"]) || self.is_named_word())
    }
}
