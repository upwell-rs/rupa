//! Which columns the sources of a query have, as far as the text and the
//! tables that are there tell.

use crate::fold::Context;
use crate::fold::names::Qualified;
use crate::fold::sql::objects::{Depends, Origin, Output, Query, Source};

/// The columns of something a query takes rows from, or gives.
#[derive(Debug, Default)]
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

impl<M: Clone> Context<M> {
    /// The columns the query at `at` gives.
    pub(super) fn outputs<'a>(&'a self, queries: &'a [Query], at: usize) -> Shown<'a> {
        self.outputs_within(queries, at, queries.len())
    }

    /// The columns `source` has.
    pub(super) fn shown<'a>(&'a self, queries: &'a [Query], source: &'a Source) -> Shown<'a> {
        self.shown_within(queries, source, queries.len())
    }

    /// Like [`Self::outputs`], looking into at most `depth` queries, since a
    /// recursive one reads itself.
    fn outputs_within<'a>(&'a self, queries: &'a [Query], at: usize, depth: usize) -> Shown<'a> {
        let query = queries.get(at).filter(|_| depth > 0);
        let Some((query, outputs)) = query.and_then(|own| Some((own, own.outputs.as_ref()?)))
        else {
            return Shown::default();
        };
        let mut shown = Shown::listed([]);

        for output in outputs {
            match output {
                Output::Named(name) => shown.columns.push(ShownColumn::own(name)),
                Output::Unsure => shown.add(Shown::default()),
                Output::All(of) => {
                    let sources: Vec<_> = query
                        .sources
                        .iter()
                        .filter(|own| of.as_ref().is_none_or(|of| own.is(of)))
                        .collect();

                    if sources.is_empty() {
                        shown.add(Shown::default());
                    }

                    for source in sources {
                        shown.add(self.shown_within(queries, source, depth - 1));
                    }

                    shown.ordered &= query.joined.is_empty() && query.natural.is_empty();
                }
            }
        }

        shown.renamed(&query.columns)
    }

    fn shown_within<'a>(
        &'a self,
        queries: &'a [Query],
        source: &'a Source,
        depth: usize,
    ) -> Shown<'a> {
        let own = match &source.origin {
            Origin::Relation(table) => self.table_columns(table),
            Origin::Join(at) => self.outputs_within(queries, *at, depth),
            Origin::Query(at) => {
                let mut own = self.outputs_within(queries, *at, depth);

                for column in &mut own.columns {
                    column.of = None;
                }

                own
            }
            Origin::Listed => {
                return Shown::listed(source.columns.iter().map(String::as_str));
            }
            Origin::Unknown => Shown::default(),
        };

        own.renamed(&source.columns)
    }

    /// The columns of `table`, if it is one that is known.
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
            whole: true,
            ordered: true,
        }
    }
}
