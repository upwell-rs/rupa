//! The keys an engine names itself and the indexes it makes for foreign
//! keys, and where key names must be unique.

use rupa_core::schema::{ConstraintKind, ForeignKey, ReferentialAction};

use super::names::{self, Space};
use super::state::{ConstraintState, IndexState, Made, Named, TableState};
use crate::{
    DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart, DatabaseReferentialAction, Engine,
};

impl<M: Clone> super::Context<M> {
    /// The unique constraint of a column declared `UNIQUE`, under the name
    /// the engine gives it.
    pub(super) fn column_unique(&mut self, by: &M, at: usize, column: &str) {
        let name = match self.engine {
            Engine::MySql => names::mysql_index(column, |name| self.taken(at, name)),
            _ => names::postgres(&self.tables[at].name, column, "key", |name| {
                self.taken(at, name)
            }),
        };
        let named = Named {
            made: self.made(by),
            name,
        };

        self.tables[at].constraints.push(ConstraintState {
            named,
            kind: ConstraintKind::Unique,
            columns: vec![column.to_owned()],
        });
    }

    /// A foreign key of the table `at` under the name the engine gives it,
    /// and on MySQL the index it makes for the key unless one leads with its
    /// columns.
    pub(super) fn foreign_key(&mut self, by: &M, at: usize, key: &ForeignKey) {
        let columns: Vec<String> = key.columns.iter().map(|&c| c.to_owned()).collect();
        let state = &self.tables[at];
        let name = match self.engine {
            Engine::Postgres => Some(names::postgres(
                &state.name,
                &columns.join("_"),
                "fkey",
                |n| self.taken(at, n),
            )),
            Engine::MySql => Some(names::mysql_foreign_key(
                &state.name,
                state
                    .foreign_keys
                    .iter()
                    .filter_map(|key| key.name.as_deref()),
            )),
            Engine::Sqlite => None,
        };
        let references = key.references;
        let index = (self.engine == Engine::MySql && !self.leads(at, &columns))
            .then(|| names::mysql_index(&columns[0], |n| self.taken(at, n)));
        let made = self.made(by);
        let state = &mut self.tables[at];

        if let Some(index) = index {
            let parts = columns
                .iter()
                .cloned()
                .map(DatabaseIndexPart::Column)
                .collect();

            state.indexes.push(IndexState {
                made,
                index: DatabaseIndex::new(index, parts),
                implicit: true,
            });
        }

        state.foreign_keys.push(DatabaseForeignKey {
            name,
            schema: references.table.schema.map(str::to_owned),
            on_delete: match key.on_delete {
                ReferentialAction::NoAction => DatabaseReferentialAction::NoAction,
                ReferentialAction::Restrict => DatabaseReferentialAction::Restrict,
                ReferentialAction::Cascade => DatabaseReferentialAction::Cascade,
                ReferentialAction::SetNull => DatabaseReferentialAction::SetNull,
            },
            ..DatabaseForeignKey::new(
                columns,
                references.table.name,
                references.columns.iter().map(|&c| c.to_owned()).collect(),
            )
        });
    }

    /// Whether a key or index of the table `at` starts with `columns`, as
    /// MySQL needs for a foreign key.
    pub(super) fn leads(&self, at: usize, columns: &[String]) -> bool {
        self.key_columns(at)
            .iter()
            .any(|(key, _)| self.starts(key, columns))
    }

    /// Drops the indexes MySQL made for foreign keys of the table `at` that
    /// another key or index now serves.
    pub(super) fn retire_implicit(&mut self, at: usize) {
        let keys = self.key_columns(at);
        let retired: Vec<bool> = keys
            .iter()
            .filter(|(_, implicit)| *implicit)
            .map(|(columns, _)| {
                self.engine == Engine::MySql
                    && keys
                        .iter()
                        .any(|(key, implicit)| !implicit && self.starts(key, columns))
            })
            .collect();
        let mut retired = retired.into_iter();

        self.tables[at]
            .indexes
            .retain(|index| !index.implicit || !retired.next().unwrap_or(false));
    }

    /// The columns of each key and whole-column index of the table `at`,
    /// and whether it is an index MySQL made for a foreign key.
    pub(super) fn key_columns(&self, at: usize) -> Vec<(Vec<String>, bool)> {
        let state = &self.tables[at];
        let indexes = state.indexes.iter().filter_map(|index| {
            let columns: Option<Vec<String>> = index
                .index
                .parts
                .iter()
                .map(|part| match part {
                    DatabaseIndexPart::Column(column) => Some(column.clone()),
                    _ => None,
                })
                .collect();

            columns.map(|columns| (columns, index.implicit))
        });
        let constraints = state
            .constraints
            .iter()
            .filter(|constraint| constraint.kind == ConstraintKind::Unique)
            .map(|constraint| (constraint.columns.clone(), false));

        std::iter::once((state.primary_key.clone(), false))
            .chain(constraints)
            .chain(indexes)
            .collect()
    }

    /// Whether `key` starts with `columns`.
    pub(super) fn starts(&self, key: &[String], columns: &[String]) -> bool {
        !columns.is_empty()
            && key.len() >= columns.len()
            && key
                .iter()
                .zip(columns)
                .all(|(a, b)| self.same(Space::Column, a, b))
    }

    /// Who made the index or unique constraint `name`, which share names in
    /// the schema of the table `at`, or on MySQL in the table.
    pub(super) fn index_made(&self, at: usize, name: &str) -> Option<&Made<M>> {
        self.key_tables(at).find_map(|state| {
            let index = state
                .indexes
                .iter()
                .find(|index| self.same(Space::Key, &index.index.name, name))
                .map(|index| &index.made);
            let unique = state
                .constraints
                .iter()
                .filter(|constraint| constraint.kind == ConstraintKind::Unique)
                .find(|constraint| self.same(Space::Key, &constraint.named.name, name))
                .map(|constraint| &constraint.named.made);

            index.or(unique)
        })
    }

    /// Who made the constraint `name` of the table `at` that a new one of
    /// `kind` can't share its name with: on PostgreSQL any, elsewhere one of
    /// the same kind.
    pub(super) fn constraint_made(
        &self,
        at: usize,
        name: &str,
        kind: ConstraintKind,
    ) -> Option<&Made<M>> {
        self.tables[at]
            .constraints
            .iter()
            .filter(|constraint| self.engine == Engine::Postgres || constraint.kind == kind)
            .find(|constraint| self.same(Space::Key, &constraint.named.name, name))
            .map(|constraint| &constraint.named.made)
    }

    /// Whether `name` is taken where the engine names the keys of the table
    /// `at`: by a key, an index or, outside MySQL, a table.
    pub(super) fn taken(&self, at: usize, name: &str) -> bool {
        let same = |other: &str| self.same(Space::Key, other, name);

        self.key_tables(at).any(|state| {
            (self.engine != Engine::MySql && self.same(Space::Table, &state.name, name))
                || state.indexes.iter().any(|index| same(&index.index.name))
                || state
                    .constraints
                    .iter()
                    .any(|constraint| same(&constraint.named.name))
                || state
                    .foreign_keys
                    .iter()
                    .any(|key| key.name.as_deref().is_some_and(same))
        })
    }

    /// The tables whose keys share names with those of the table `at`.
    pub(super) fn key_tables(&self, at: usize) -> impl Iterator<Item = &TableState<M>> {
        let schema = self.tables[at].schema.as_deref();
        let mysql = self.engine == Engine::MySql;

        self.tables
            .iter()
            .enumerate()
            .filter(move |(other, state)| {
                if mysql {
                    *other == at
                } else {
                    state.schema.as_deref() == schema
                }
            })
            .map(|(_, state)| state)
    }
}
