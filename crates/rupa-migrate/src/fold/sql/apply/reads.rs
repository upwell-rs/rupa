//! Which columns of which tables a query reads, worked out while it is made:
//! `*` stands for the columns there are then, and a name for the column of the
//! innermost query that has one.

use crate::fold::Context;
use crate::fold::names::Qualified;
use crate::fold::sql::objects::{Column, Depends, Links, Query, Reference, Source};

/// A source that is a table whose columns are known.
#[derive(Debug, Clone, Copy)]
struct Known<'a> {
    source: &'a Source,
    table: &'a Qualified,
    /// The position of the table.
    at: usize,
}

impl<M: Clone> Context<M> {
    /// Works out the columns the queries of `links` read of the tables that are
    /// known.
    pub(super) fn find_columns(&self, links: &mut Links) {
        let queries = std::mem::take(&mut links.queries);
        let mut columns = Vec::new();

        for query in &queries {
            for own in &query.named {
                self.refer(&queries, query, own, &mut columns);
            }

            if query.natural {
                self.join(query, &mut columns);
            }
        }

        self.find_fields(links, &mut columns);
        links.columns = columns;
    }

    /// Adds the columns that `own`, which `query` names, can be.
    fn refer(&self, queries: &[Query], query: &Query, own: &Reference, columns: &mut Vec<Column>) {
        let mut inner = Some(query);
        let mut certain = true;

        while let Some(query) = inner {
            let is_meant = |source: &&Source| own.of.as_ref().is_none_or(|of| source.is(of));
            let sources = query.sources.iter().filter(is_meant);
            let found: Vec<_> = sources
                .clone()
                .filter_map(|source| self.known(source))
                .filter(|known| match &own.column {
                    Some(name) => self.column_called(*known, name).is_some(),
                    None => true,
                })
                .collect();
            let joined = query.natural
                || own
                    .column
                    .as_ref()
                    .is_some_and(|name| query.joined.contains(name));
            let one = found.windows(2).all(|pair| pair[0].at == pair[1].at);
            let depends = if certain && (one || joined || own.column.is_none()) {
                Depends::Yes
            } else {
                Depends::Maybe
            };

            for known in &found {
                match &own.column {
                    Some(name) => {
                        let name = self.column_called(*known, name);

                        columns.extend(name.map(|name| known.column(name, depends)));
                    }
                    None => {
                        columns.extend(self.names(known.at).map(|name| known.column(name, depends)))
                    }
                }
            }

            if !found.is_empty()
                || own.column.is_none()
                || (own.of.is_some() && sources.clone().next().is_some())
            {
                return;
            }

            certain &= sources.clone().all(|own| self.known(own).is_some());
            inner = query.outer.and_then(|at| queries.get(at));
        }
    }

    /// Adds the columns by which `query` joins its sources without naming
    /// them. With one that isn't known they may be any, and with more than two
    /// the first may join by a column that only another has.
    fn join(&self, query: &Query, columns: &mut Vec<Column>) {
        let known: Vec<_> = query
            .sources
            .iter()
            .filter_map(|source| self.known(source))
            .collect();
        let all_known = known.len() == query.sources.len();
        let depends = if all_known && known.len() == 2 {
            Depends::Yes
        } else {
            Depends::Maybe
        };

        for (at, own) in known.iter().enumerate() {
            for name in self.names(own.at) {
                let called = own.called(self.names(own.at), name);
                let shared = known.iter().enumerate().any(|(other, source)| {
                    other != at && self.column_called(*source, called).is_some()
                });

                if shared || !all_known {
                    columns.push(own.column(name, depends));
                }
            }
        }
    }

    /// Adds the columns that `links` may name as those of a row: one it casts
    /// to, one of a function, or one in a column of what it reads.
    fn find_fields(&self, links: &Links, columns: &mut Vec<Column>) {
        let called = self
            .reader
            .objects
            .living
            .iter()
            .filter(|own| own.key.kind.is_routine() && links.calls.contains(&own.key.name))
            .flat_map(|own| &own.links.types);
        let within = links
            .reads
            .iter()
            .filter_map(|name| self.find_table(name.table()))
            .flat_map(|at| &self.tables[at].columns)
            .filter_map(|column| column.uses.as_ref())
            .map(|used| &used.ty);
        let fields = within
            .chain(&links.types)
            .filter(|_| !links.fields.is_empty())
            .map(|ty| (ty, false));

        for (ty, every) in called.map(|ty| (ty, links.every)).chain(fields) {
            let names = self
                .find_table(ty.table())
                .into_iter()
                .flat_map(|at| self.names(at))
                .filter(|name| every || links.words.iter().any(|own| own == name));

            columns.extend(names.map(|name| Column {
                table: ty.clone(),
                name: name.to_owned(),
                depends: Depends::Maybe,
            }));
        }
    }

    fn known<'a>(&self, source: &'a Source) -> Option<Known<'a>> {
        let table = source.relation.as_ref()?;

        Some(Known {
            source,
            table,
            at: self.find_table(table.table())?,
        })
    }

    /// The names of the columns of the table `at`.
    fn names(&self, at: usize) -> impl Iterator<Item = &str> {
        self.tables[at]
            .columns
            .iter()
            .map(|column| column.column.name.as_str())
    }

    /// The column of `known` that its query calls `name`.
    fn column_called(&self, known: Known<'_>, name: &str) -> Option<&str> {
        let given = known.source.columns.iter().position(|own| own == name);

        match given {
            Some(at) => self.names(known.at).nth(at),
            None => self
                .names(known.at)
                .skip(known.source.columns.len())
                .find(|own| *own == name),
        }
    }
}

impl<'a> Known<'a> {
    fn column(&self, name: &str, depends: Depends) -> Column {
        Column {
            table: self.table.clone(),
            name: name.to_owned(),
            depends,
        }
    }

    /// What its query calls the column `name`, one of `names`.
    fn called<'n>(&self, mut names: impl Iterator<Item = &'n str>, name: &'n str) -> &'n str
    where
        'a: 'n,
    {
        names
            .position(|own| own == name)
            .and_then(|at| self.source.columns.get(at))
            .map_or(name, String::as_str)
    }
}
