//! The columns a query names, as it writes them, and which those are.

use super::links::Depends;
use crate::fold::names::Qualified;

/// One query, as it is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::fold::sql) struct Query {
    /// Whose columns it can name too.
    pub(in crate::fold::sql) outer: Option<Scope>,
    pub(in crate::fold::sql) sources: Vec<Source>,
    pub(in crate::fold::sql) named: Vec<Reference>,
    /// The columns `USING` joins by, which are one column each.
    pub(in crate::fold::sql) joined: Vec<String>,
    pub(in crate::fold::sql) natural: Vec<Natural>,
    /// The columns it gives; `None` if they aren't known.
    pub(in crate::fold::sql) outputs: Option<Vec<Output>>,
    /// The names `WITH` gives to its first columns.
    pub(in crate::fold::sql) columns: Vec<String>,
}

/// Which sources of a query a name can be of, by their positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold::sql) struct Seen {
    pub(in crate::fold::sql) from: usize,
    pub(in crate::fold::sql) to: usize,
}

/// A query around another, and the sources the inner one can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold::sql) struct Scope {
    /// The position of the query.
    pub(in crate::fold::sql) at: usize,
    pub(in crate::fold::sql) seen: Seen,
}

/// A `NATURAL JOIN` of the sources up to `middle` with those from there on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold::sql) struct Natural {
    pub(in crate::fold::sql) seen: Seen,
    pub(in crate::fold::sql) middle: usize,
}

/// A column a query gives, or several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) enum Output {
    Named(String),
    /// Every column of what the query reads, or of one source of it.
    All(Option<Qualified>),
    /// What the text doesn't tell the names of.
    Unsure,
}

/// Something a query takes rows from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Source {
    /// What the query calls it.
    pub(in crate::fold::sql) alias: String,
    pub(in crate::fold::sql) origin: Origin,
    /// The names an alias gives to its first columns.
    pub(in crate::fold::sql) columns: Vec<String>,
}

/// What a source is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) enum Origin {
    Relation(Qualified),
    /// The query at this position.
    Query(usize),
    /// Joined relations with one alias, which are the sources of the query at
    /// this position.
    Join(usize),
    /// Something that has only the columns its alias lists.
    Listed,
    /// A function, whose columns aren't known.
    Unknown,
}

/// A column a query names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Reference {
    /// The name before it.
    pub(in crate::fold::sql) of: Option<Qualified>,
    /// Its own; `None` for all, as `*` says.
    pub(in crate::fold::sql) column: Option<String>,
    pub(in crate::fold::sql) seen: Seen,
    pub(in crate::fold::sql) place: Place,
}

/// Where a name stands, which tells what else than a column of a source it can
/// be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::fold::sql) enum Place {
    /// Nothing else.
    #[default]
    Value,
    /// A whole item of `ORDER BY` or `DISTINCT ON`: a column the query gives
    /// comes first.
    Ordered,
    /// A whole item of `GROUP BY`: a column the query gives comes after those
    /// of its own sources.
    Grouped,
    /// Before the parentheses with the source: a function comes first.
    Call,
}

/// A column of a table that something reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Column {
    pub(in crate::fold::sql) table: Qualified,
    pub(in crate::fold::sql) name: String,
    /// Whether it surely is that of this table.
    pub(in crate::fold::sql) depends: Depends,
}

impl Seen {
    /// Every source.
    pub(in crate::fold::sql) const ALL: Self = Self::up_to(usize::MAX);

    /// The first `to` sources.
    pub(in crate::fold::sql) const fn up_to(to: usize) -> Self {
        Self { from: 0, to }
    }
}

impl Query {
    /// This query after `count` others.
    pub(super) fn moved(mut self, count: usize, outer: Option<Scope>) -> Self {
        for source in &mut self.sources {
            if let Origin::Query(at) | Origin::Join(at) = &mut source.origin {
                *at += count;
            }
        }

        Self {
            outer: self
                .outer
                .map(|own| Scope {
                    at: own.at + count,
                    ..own
                })
                .or(outer),
            ..self
        }
    }

    /// The sources of it that `seen` tells.
    pub(in crate::fold::sql) fn seen(&self, seen: Seen) -> impl Iterator<Item = &Source> {
        self.sources.iter().take(seen.to).skip(seen.from)
    }
}

impl Source {
    /// Whether `of` before a column means this one.
    pub(in crate::fold::sql) fn is(&self, of: &Qualified) -> bool {
        let schema = match &self.origin {
            Origin::Relation(own) => own.schema.as_ref(),
            _ => None,
        };

        self.alias == of.name && (of.schema.is_none() || of.schema.as_ref() == schema)
    }
}

impl Reference {
    /// The column `column` where a value goes, without anything before it.
    pub(in crate::fold::sql) const fn value(column: String) -> Self {
        Self {
            of: None,
            column: Some(column),
            seen: Seen::ALL,
            place: Place::Value,
        }
    }

    /// Every column, or every one of `of`.
    pub(in crate::fold::sql) const fn all(of: Option<Qualified>) -> Self {
        Self {
            of,
            column: None,
            seen: Seen::ALL,
            place: Place::Value,
        }
    }
}
