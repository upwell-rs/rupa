//! Which columns the sources of a query have, as far as the text and the
//! tables that are there tell.

use std::collections::HashSet;

use crate::fold::names::Qualified;
use crate::fold::sql::objects::{Depends, Origin, Output, Query, Source};
use crate::fold::{Context, Mode};

/// The most columns a query can give in PostgreSQL.
const MOST_COLUMNS: usize = 1664;

/// The queries of a statement, and what each gives.
pub(super) struct Given<'a> {
    pub(super) queries: &'a [Query],
    /// `None` for one that isn't worked out yet.
    outputs: Vec<Option<Shown<'a>>>,
}

/// The columns of something a query takes rows from, or gives.
#[derive(Debug, Clone, Default)]
pub(super) struct Shown<'a> {
    pub(super) columns: Vec<ShownColumn<'a>>,
    /// Whether it has no others.
    pub(super) whole: bool,
    /// Whether they are all there in order.
    ordered: bool,
}

/// One of them.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShownColumn<'a> {
    pub(super) name: &'a str,
    /// The table and its column that a query which names this one reads. A
    /// query within reads its own.
    pub(super) of: Option<(&'a Qualified, &'a str)>,
    /// Whether this surely is what has the name.
    pub(super) certain: bool,
}

impl<'a> Shown<'a> {
    /// Those with the names `names`, and no others.
    fn listed(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            columns: names.into_iter().map(ShownColumn::own).collect(),
            whole: true,
            ordered: true,
        }
    }

    /// Whether one is called `name`.
    pub(super) fn has(&self, name: &str) -> Depends {
        self.columns
            .iter()
            .filter(|own| own.name == name)
            .map(|own| own.certainty())
            .max()
            .unwrap_or(if self.whole {
                Depends::No
            } else {
                Depends::Maybe
            })
    }

    /// The same with the names `names` for the first. Without knowing the
    /// order, each can be any.
    fn renamed(mut self, names: &'a [String]) -> Self {
        if names.is_empty() {
            return self;
        }

        if self.whole && self.ordered {
            for (own, name) in self.columns.iter_mut().zip(names) {
                own.name = name;
            }

            return self;
        }

        let read = self.columns.iter().filter(|own| own.of.is_some());
        let read: Vec<_> = read.copied().collect();
        let mut columns: Vec<_> = names.iter().map(|name| ShownColumn::own(name)).collect();

        for name in names {
            columns.extend(read.iter().map(|own| ShownColumn {
                name,
                certain: false,
                ..*own
            }));
        }

        columns.extend(read.iter().map(|own| ShownColumn {
            certain: false,
            ..*own
        }));

        Self {
            columns,
            whole: false,
            ordered: false,
        }
    }

    /// The same as those of a query, which reads what they are of itself. A
    /// name is kept once where the order isn't known, or none can be, so that
    /// queries of queries don't add up.
    fn of_query(mut self) -> Self {
        let mut seen = HashSet::new();

        for column in &mut self.columns {
            column.of = None;
        }

        if !self.ordered || self.columns.len() > MOST_COLUMNS {
            self.ordered = false;
            self.columns
                .retain(|own| seen.insert((own.name, own.certain)));
        }

        self
    }

    fn add(&mut self, other: Self) {
        self.columns.extend(other.columns);
        self.ordered &= other.ordered && other.whole;
        self.whole &= other.whole;
    }
}

impl<'a> ShownColumn<'a> {
    const fn own(name: &'a str) -> Self {
        Self {
            name,
            of: None,
            certain: true,
        }
    }

    pub(super) const fn certainty(&self) -> Depends {
        if self.certain {
            Depends::Yes
        } else {
            Depends::Maybe
        }
    }
}

impl<'a> Given<'a> {
    /// The query at `at` with the columns it gives.
    pub(super) fn get(&self, at: usize) -> Option<(&'a Query, &Shown<'a>)> {
        self.queries.get(at).zip(self.outputs.get(at)?.as_ref())
    }
}

impl<M: Clone> Context<M> {
    /// Works out what each of `queries` gives.
    pub(super) fn given<'a>(&'a self, queries: &'a [Query]) -> Given<'a> {
        let mut given = Given {
            queries,
            outputs: vec![None; queries.len()],
        };

        for at in 0..queries.len() {
            self.give(&mut given, at);
        }

        given
    }

    /// Works out what the query at `at` gives, and before that what those give
    /// that it reads. One that reads itself gives what isn't known.
    fn give<'a>(&'a self, given: &mut Given<'a>, at: usize) {
        let Some(query) = given.queries.get(at) else {
            return;
        };

        if given.outputs[at].is_some() {
            return;
        }

        given.outputs[at] = Some(Shown::default());

        for source in &query.sources {
            if let Origin::Query(at) | Origin::Join(at) = source.origin {
                self.give(given, at);
            }
        }

        given.outputs[at] = Some(self.outputs(given, query));
    }

    /// The columns `query` gives.
    fn outputs<'a>(&'a self, given: &Given<'a>, query: &'a Query) -> Shown<'a> {
        let Some(outputs) = &query.outputs else {
            return Shown::default();
        };
        let mut shown = Shown::listed([]);

        for output in outputs {
            match output {
                Output::Named(name) => shown.columns.push(ShownColumn::own(name)),
                Output::Unsure => shown.add(Shown::default()),
                Output::All(of) => {
                    let mut sources = query
                        .sources
                        .iter()
                        .filter(|own| of.as_ref().is_none_or(|of| own.is(of)))
                        .peekable();

                    if sources.peek().is_none() {
                        shown.add(Shown::default());
                    }

                    for source in sources {
                        shown.add(self.shown(given, source));
                    }

                    shown.ordered &= query.joined.is_empty() && query.natural.is_empty();
                }
            }
        }

        shown
    }

    /// The columns `source` has.
    pub(super) fn shown<'a>(&'a self, given: &Given<'a>, source: &'a Source) -> Shown<'a> {
        let gives = |at: usize| {
            given
                .get(at)
                .map_or_else(Shown::default, |(_, own)| own.clone())
        };
        let own = match &source.origin {
            Origin::Relation(table) => self.table_columns(table),
            Origin::Join(at) => gives(*at),
            Origin::Query(at) => {
                let columns = given.queries.get(*at).map_or(&[][..], |own| &own.columns);

                gives(*at).of_query().renamed(columns)
            }
            Origin::Listed => {
                return Shown::listed(source.columns.iter().map(String::as_str));
            }
            Origin::Unknown => Shown::default(),
        };

        own.renamed(&source.columns)
    }

    /// The columns of `table`, if it is one that is known. A check doesn't know
    /// all of any.
    fn table_columns<'a>(&'a self, table: &'a Qualified) -> Shown<'a> {
        let Some(at) = self.find_table(table.table()) else {
            return Shown::default();
        };
        let columns = self.tables[at].columns.iter().map(|own| {
            let name = own.column.name.as_str();

            ShownColumn {
                of: Some((table, name)),
                ..ShownColumn::own(name)
            }
        });

        Shown {
            columns: columns.collect(),
            whole: self.mode == Mode::Fold,
            ordered: true,
        }
    }
}
