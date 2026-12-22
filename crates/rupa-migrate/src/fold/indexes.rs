//! Steps on indexes, where their names must be unique, and which of them
//! serve a key.

use std::sync::Arc;

use rupa_core::dialect::DynDialect;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ConstraintKind, Index};
use rupa_sql::RenderError;
use rupa_sql::ddl::IndexKeyText;

use super::FoldErrorKind;
use super::names::{self, Name, Space};
use super::state::{Made, Scope, TableState};
use crate::{DatabaseIndex, DatabaseIndexPart, Engine};

/// An index, as a step planned it or MySQL made it for a foreign key.
#[derive(Debug, Clone)]
pub(super) struct IndexState<M> {
    pub(super) made: Made<M>,
    pub(super) index: DatabaseIndex,
    /// The step's own index; `None` for one MySQL made.
    pub(super) planned: Option<PlannedIndex>,
}

/// An index as a step planned it.
#[derive(Debug, Clone)]
pub(super) struct PlannedIndex {
    index: Arc<Index>,
    /// Every column its key and condition name, with its name now.
    columns: Vec<(&'static str, &'static str)>,
}

impl PlannedIndex {
    /// `index` with its columns under the names they have.
    fn new(index: &Index, text: &IndexKeyText) -> Self {
        Self {
            index: Arc::new(index.clone()),
            columns: text.columns.iter().map(|&name| (name, name)).collect(),
        }
    }

    /// Whether the key or condition names a column `same` picks.
    pub(super) fn names(&self, same: impl Fn(&str) -> bool) -> bool {
        self.columns.iter().any(|(_, now)| same(now))
    }
}

impl<M> IndexState<M> {
    /// Renames a column in the key and condition, which PostgreSQL and
    /// SQLite rewrite. MySQL refuses it for a column an expression names.
    pub(super) fn rename_column(
        &mut self,
        engine: Engine,
        from: &str,
        to: &'static str,
    ) -> Result<(), RenderError> {
        let same = |name: &str| names::same(engine, Space::Column, name, from);

        for part in &mut self.index.parts {
            if let DatabaseIndexPart::Column(column) = part
                && same(column)
            {
                to.clone_into(column);
            }
        }

        if engine == Engine::MySql {
            return Ok(());
        }

        if let Some(planned) = self.planned.as_mut().filter(|planned| planned.names(same)) {
            for (_, now) in planned.columns.iter_mut().filter(|(_, now)| same(now)) {
                *now = to;
            }

            self.index = database_index(
                &planned.index,
                key_text(engine, &planned.index, &planned.columns)?,
            );
        }

        Ok(())
    }

    /// The columns of the key, if it has no expression.
    fn columns(&self) -> Option<Vec<&str>> {
        self.index
            .parts
            .iter()
            .map(|part| match part {
                DatabaseIndexPart::Column(column) => Some(column.as_str()),
                _ => None,
            })
            .collect()
    }
}

impl<M: Clone> super::Context<M> {
    pub(super) fn create_index(&mut self, by: &M, index: &Index) -> Result<(), FoldErrorKind<M>> {
        let text = key_text(self.engine, index, &[])?;
        let columns: Vec<&str> = text
            .parts
            .iter()
            .take_while(|part| !part.expression)
            .map(|part| part.text.as_str())
            .collect();
        let at = self.table(index.table)?;
        let Some((scope, name)) = self.index_scope(index.table, at, index.name) else {
            return Ok(());
        };

        self.touch(name);
        self.fresh(self.index_made(scope, name, &columns), scope, name)?;

        if let Some(at) = at {
            for column in index.columns() {
                self.indexed(at, column.name)?;
            }
        }

        self.forget_index(scope, name);

        let Some(at) = at else {
            self.bury(scope, name, None);

            return Ok(());
        };
        let planned = PlannedIndex::new(index, &text);
        let made = self.made(by);

        self.unbury(scope, name);
        self.tables[at].indexes.push(IndexState {
            made,
            index: database_index(index, text),
            planned: Some(planned),
        });
        self.retire_implicit(at);

        Ok(())
    }

    /// Checks that a column to index lives. SQLite takes the quoted name of
    /// a missing one as a string, so there a check refuses none.
    fn indexed(&mut self, at: usize, column: &str) -> Result<(), FoldErrorKind<M>> {
        if self.engine == Engine::Sqlite && self.mode == super::Mode::Check {
            return Ok(());
        }

        self.column(at, column).map(drop)
    }

    /// Drops index `name`. Only MySQL looks at the table: elsewhere the
    /// schema the step names it with is all that says which index it is.
    pub(super) fn drop_index(
        &mut self,
        by: &M,
        table: TableRef,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let at = if self.engine == Engine::MySql {
            self.table(table)?
        } else {
            None
        };

        match self.index_scope(table, at, name) {
            Some((scope, name)) => self.drop_key(by, scope, name),
            None => Ok(()),
        }
    }

    /// Drops the index `name`, or on MySQL the unique constraint, which is
    /// an index there.
    pub(super) fn drop_key(
        &mut self,
        by: &M,
        scope: Scope<'_>,
        name: Name<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        self.touch(name);

        let mysql = self.engine == Engine::MySql;
        let found = self
            .sharing(scope, name.schema)
            .any(|table| self.has_index(table, name) || (mysql && self.has_unique(table, name)));

        if self.resolve(found.then_some(()), scope, name)?.is_some() {
            self.forget_index(scope, name);
            self.bury(scope, name, self.end(by, None));
        }

        Ok(())
    }

    /// Where index `name` of `table`, found at `at`, is unique, and its
    /// name there; `None` on MySQL without the table.
    pub(super) fn index_scope<'n>(
        &self,
        table: TableRef,
        at: Option<usize>,
        name: &'n str,
    ) -> Option<(Scope<'static>, Name<'n>)> {
        if self.engine == Engine::MySql {
            return at.map(|at| (Scope::Table(at), Name::member(Space::Index, name)));
        }

        Some((
            Scope::Indexes(table.name),
            Name {
                space: Space::Index,
                schema: table.schema,
                name,
            },
        ))
    }

    /// Who made the index or unique constraint that keeps a new key over
    /// `columns` from the name `name`. SQLite names no unique constraint,
    /// and MySQL gives up its own index for a key that serves as well.
    pub(super) fn index_made(
        &self,
        scope: Scope<'_>,
        name: Name<'_>,
        columns: &[&str],
    ) -> Option<&Made<M>> {
        let replaced = |index: &IndexState<M>| {
            index.planned.is_none()
                && index
                    .columns()
                    .is_some_and(|served| self.starts(columns, &served))
        };

        self.sharing(scope, name.schema).find_map(|table| {
            let index = table
                .indexes
                .iter()
                .find(|index| self.same(Space::Index, &index.index.name, name.name))
                .filter(|index| !replaced(index))
                .map(|index| &index.made);
            let unique = table
                .constraints
                .iter()
                .filter(|_| self.engine != Engine::Sqlite)
                .find(|constraint| constraint.is_unique(self.engine, name.name))
                .map(|constraint| &constraint.made);

            index.or(unique)
        })
    }

    /// Forgets the indexes and unique constraints named `name`.
    pub(super) fn forget_index(&mut self, scope: Scope<'_>, name: Name<'_>) {
        let engine = self.engine;
        let shared: Vec<bool> = self
            .tables
            .iter()
            .enumerate()
            .map(|(at, table)| shares(engine, scope, name.schema, at, table))
            .collect();

        for (table, _) in self.tables.iter_mut().zip(shared).filter(|(_, s)| *s) {
            table
                .indexes
                .retain(|index| !names::same(engine, Space::Index, &index.index.name, name.name));
            table
                .constraints
                .retain(|c| engine == Engine::Sqlite || !c.is_unique(engine, name.name));
        }
    }

    /// The tables whose indexes share names in `scope`: one on MySQL, those
    /// of `schema` elsewhere.
    pub(super) fn sharing(
        &self,
        scope: Scope<'_>,
        schema: Option<&str>,
    ) -> impl Iterator<Item = &TableState<M>> {
        self.tables
            .iter()
            .enumerate()
            .filter(move |(at, table)| shares(self.engine, scope, schema, *at, table))
            .map(|(_, table)| table)
    }

    fn has_index(&self, table: &TableState<M>, name: Name<'_>) -> bool {
        table
            .indexes
            .iter()
            .any(|index| self.same(Space::Index, &index.index.name, name.name))
    }

    fn has_unique(&self, table: &TableState<M>, name: Name<'_>) -> bool {
        table
            .constraints
            .iter()
            .any(|constraint| constraint.is_unique(self.engine, name.name))
    }

    /// Whether a key or index of the table `at` starts with `columns`, as
    /// MySQL needs for a foreign key.
    pub(super) fn leads(&self, at: usize, columns: &[&str]) -> bool {
        self.key_columns(at)
            .iter()
            .any(|(key, _)| self.starts(key, columns))
    }

    /// Drops the indexes MySQL made for foreign keys of the table `at` that
    /// another key or index now serves.
    pub(super) fn retire_implicit(&mut self, at: usize) {
        let keys = self.key_columns(at);
        let retired: Vec<bool> = self.tables[at]
            .indexes
            .iter()
            .map(|index| {
                index.planned.is_none()
                    && index.columns().is_some_and(|columns| {
                        keys.iter()
                            .any(|(key, implicit)| !implicit && self.starts(key, &columns))
                    })
            })
            .collect();
        let mut retired = retired.into_iter();

        self.tables[at]
            .indexes
            .retain(|_| !retired.next().unwrap_or(false));
    }

    /// The columns of each key and whole-column index of the table `at`,
    /// and whether it is an index MySQL made for a foreign key.
    fn key_columns(&self, at: usize) -> Vec<(Vec<&str>, bool)> {
        let state = &self.tables[at];
        let indexes = state
            .indexes
            .iter()
            .filter_map(|index| Some((index.columns()?, index.planned.is_none())));
        let uniques = state
            .constraints
            .iter()
            .filter(|constraint| constraint.kind == ConstraintKind::Unique)
            .map(|constraint| (borrowed(&constraint.columns), false));

        std::iter::once((borrowed(&state.primary_key), false))
            .chain(uniques)
            .chain(indexes)
            .collect()
    }

    /// Whether `key` starts with `columns`.
    fn starts(&self, key: &[&str], columns: &[&str]) -> bool {
        !columns.is_empty()
            && key.len() >= columns.len()
            && key
                .iter()
                .zip(columns)
                .all(|(a, b)| self.same(Space::Column, a, b))
    }
}

/// Whether the indexes of `table`, at `at`, share names in `scope`.
fn shares<M>(
    engine: Engine,
    scope: Scope<'_>,
    schema: Option<&str>,
    at: usize,
    table: &TableState<M>,
) -> bool {
    match scope {
        Scope::Table(own) if engine == Engine::MySql => own == at,
        _ => table.schema.as_deref() == schema,
    }
}

fn borrowed(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

fn key_text(
    engine: Engine,
    index: &Index,
    renamed: &[(&'static str, &'static str)],
) -> Result<IndexKeyText, RenderError> {
    rupa_sql::ddl::index_key_text(index, renamed, &DynDialect::new(engine.dialect()))
}

/// `index` as a database reports it, with its key written as `text`.
fn database_index(index: &Index, text: IndexKeyText) -> DatabaseIndex {
    let parts = text
        .parts
        .into_iter()
        .map(|part| {
            if part.expression {
                DatabaseIndexPart::Expression(part.text)
            } else {
                DatabaseIndexPart::Column(part.text)
            }
        })
        .collect();

    DatabaseIndex {
        unique: index.unique,
        predicate: text.predicate,
        ..DatabaseIndex::new(index.name, parts)
    }
}
