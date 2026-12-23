//! Which columns of which tables a query reads, worked out while it is made:
//! `*` stands for the columns there are then, and a name for the column of the
//! innermost query that has one.

use super::sources::{Given, Shown, ShownColumn};
use crate::fold::Context;
use crate::fold::sql::objects::{
    Column, Depends, Links, Natural, Place, Query, Reference, Scope, Seen,
};

impl<M: Clone> Context<M> {
    /// Works out the columns the queries of `links` read of the tables that are
    /// known.
    pub(super) fn find_columns(&self, links: &mut Links) {
        let queries = std::mem::take(&mut links.queries);
        let given = self.given(&queries);
        let mut columns = Vec::new();

        for (at, query) in queries.iter().enumerate() {
            for own in &query.named {
                let word = own.column.as_ref();
                let settled = self.refer(&given, at, own, &mut columns);

                links.words.extend(word.filter(|_| !settled).cloned());
            }

            for own in &query.natural {
                self.join(&given, query, own, &mut columns);
            }
        }

        self.find_fields(links, &mut columns);
        links.columns = columns;
    }

    /// Adds the columns that `own`, which the query at `at` names, can be, and
    /// tells whether it surely is something else than a column of a table.
    fn refer(
        &self,
        given: &Given<'_>,
        at: usize,
        own: &Reference,
        columns: &mut Vec<Column>,
    ) -> bool {
        let named = own.column.as_deref();
        let mut certain = own.place != Place::Call || !self.is_routine(named);
        let mut place = own.place;
        let mut scope = Some(Scope { at, seen: own.seen });

        if place == Place::Ordered && given.gives(at, named, &mut certain) {
            return true;
        }

        while let Some((at, query, seen)) =
            scope.and_then(|own| Some((own.at, given.queries.get(own.at)?, own.seen)))
        {
            let sources: Vec<_> = query
                .seen(seen)
                .filter(|source| own.of.as_ref().is_none_or(|of| source.is(of)))
                .map(|source| self.shown(given, source))
                .collect();
            let whole = sources.iter().all(|own| own.whole);
            let found: Vec<_> = sources
                .iter()
                .flat_map(|own| &own.columns)
                .filter(|own| named.is_none_or(|name| own.name == name))
                .collect();
            let joined = named.is_none_or(|name| query.joined.iter().any(|own| own == name));
            let one = found.windows(2).all(|pair| pair[0].of == pair[1].of);
            let sure = certain && (one || joined || !query.natural.is_empty());

            columns.extend(found.iter().filter_map(|own| own.column(sure)));

            if !found.is_empty() {
                return certain && whole && found.iter().all(|own| own.of.is_none() && own.certain);
            }

            if own.of.is_none() && named.is_none() || own.of.is_some() && !sources.is_empty() {
                return certain && whole;
            }

            if std::mem::take(&mut place) == Place::Grouped && given.gives(at, named, &mut certain)
            {
                return whole;
            }

            certain &= whole;
            scope = query.outer;
        }

        false
    }

    /// Adds the columns by which `query` joins its sources without naming
    /// them: those that both sides of `own` have.
    fn join(&self, given: &Given<'_>, query: &Query, own: &Natural, columns: &mut Vec<Column>) {
        let side = |from: usize, to: usize| -> Vec<Shown<'_>> {
            query
                .seen(Seen { from, to })
                .map(|source| self.shown(given, source))
                .collect()
        };
        let left = side(own.seen.from, own.middle);
        let right = side(own.middle, own.seen.to);

        for (own, other) in [(&left, &right), (&right, &left)] {
            for column in own.iter().flat_map(|own| &own.columns) {
                let shared = other.iter().map(|other| other.has(column.name)).max();

                match shared.unwrap_or(Depends::No) {
                    Depends::No => {}
                    shared => columns.extend(column.column(shared == Depends::Yes)),
                }
            }
        }
    }

    /// Whether a function is called `name`.
    fn is_routine(&self, name: Option<&str>) -> bool {
        self.reader.objects.routines().any(|own| Some(own) == name)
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
                .flat_map(|at| &self.tables[at].columns)
                .map(|column| column.column.name.as_str())
                .filter(|name| every || links.words.iter().any(|own| own == name));

            columns.extend(names.map(|name| Column {
                table: ty.clone(),
                name: name.to_owned(),
                depends: Depends::Maybe,
            }));
        }
    }
}

impl Given<'_> {
    /// Whether the query at `at` surely gives a column `name`. If it only may,
    /// nothing else that has the name is `certain` to be meant.
    fn gives(&self, at: usize, name: Option<&str>, certain: &mut bool) -> bool {
        let given = self
            .get(at)
            .zip(name)
            .map_or(Depends::No, |((_, outputs), name)| outputs.has(name));

        *certain &= given != Depends::Maybe;

        given == Depends::Yes
    }
}

impl ShownColumn<'_> {
    /// The column of a table that a query which names this one reads, if any.
    fn column(&self, sure: bool) -> Option<Column> {
        let (table, name) = self.of?;

        Some(Column {
            table: table.clone(),
            name: name.to_owned(),
            depends: if sure {
                self.certainty()
            } else {
                Depends::Maybe
            },
        })
    }
}
