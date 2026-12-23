//! Steps on indexes, and where their names must be unique.

use rupa_core::schema::{ColumnType, Index, IndexColumn};
use rupa_sql::ddl::{IndexKeyPartKind, IndexRefusal};
use rupa_sql::{RenderError, SchemaError};

use super::FoldErrorKind;
use super::index::{IndexState, PlannedIndex, Source, database_index, key_text};
use super::names::{Name, Space};
use super::parts::{Made, TableState};
use super::state::Scope;
use crate::{DatabaseColumnType, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn create_index(&mut self, by: &M, index: &Index) -> Result<(), FoldErrorKind<M>> {
        let text = key_text(self.engine, index, &[])?;
        let columns: Vec<&str> = text
            .parts
            .iter()
            .take_while(|part| part.kind == IndexKeyPartKind::Column)
            .map(|part| part.text.as_str())
            .collect();
        let table = self.canonical(index.table.into());
        let at = self.table(table)?;
        let Some((scope, name)) = self.index_scope(table, at, index.name) else {
            return Ok(());
        };

        self.touch(name);
        self.fresh(self.index_made(scope, name, &columns), scope, name)?;

        if let Some(at) = at {
            for column in index.columns() {
                self.indexed(at, column.name)?;

                if let Some(ty) = self.unbounded(at, column) {
                    return Err(RenderError::from(SchemaError::Index {
                        index: index.name,
                        dialect: self.engine.dialect(),
                        reason: IndexRefusal::Unbounded {
                            column: column.name,
                            ty,
                        },
                    })
                    .into());
                }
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
            source: Source::Planned(planned),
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

    /// The type of the column `column` of the table `at`, if a step only names
    /// the column and MySQL can't key it: unbounded text or bytes, or JSON.
    /// Where a step gives the type, rendering has refused that.
    pub(super) fn unbounded(&self, at: usize, column: &IndexColumn) -> Option<ColumnType> {
        let state = self
            .find_column(at, column.name)
            .filter(|_| self.engine == Engine::MySql && column.is_untyped())
            .map(|own| &self.tables[at].columns[own])
            .filter(|state| state.made.certain(self.epoch))?;
        let keyless = ["text", "blob", "json"]
            .iter()
            .any(|kind| state.column.declared.ends_with(kind));

        match state.column.ty {
            DatabaseColumnType::Known(ty) if keyless => Some(ty),
            _ => None,
        }
    }

    /// Drops index `name`. Only MySQL looks at the table: elsewhere the
    /// schema the step names it with is all that says which index it is.
    pub(super) fn drop_index(
        &mut self,
        by: &M,
        table: Name<'_>,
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
        let mysql = self.engine == Engine::MySql;
        let found = self.sharing(scope, name.schema).any(|table| {
            self.has_index(table, name.name) || (mysql && self.has_unique(table, name.name))
        });

        self.touch(name);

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
        table: Name<'n>,
        at: Option<usize>,
        name: &'n str,
    ) -> Option<(Scope<'n>, Name<'n>)> {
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
            index.source.is_implicit()
                && index
                    .columns()
                    .is_some_and(|served| self.starts(columns, &served))
        };

        self.sharing(scope, name.schema).find_map(|table| {
            let index = table
                .indexes
                .iter()
                .find(|index| index.is(self.engine, name.name))
                .filter(|index| !replaced(index))
                .map(|index| &index.made);
            let unique = table
                .constraints
                .iter()
                .filter(|_| self.engine != Engine::Sqlite)
                .find(|constraint| constraint.is_index(self.engine, name.name))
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
            table.indexes.retain(|index| !index.is(engine, name.name));
            table
                .constraints
                .retain(|c| engine == Engine::Sqlite || !c.is_index(engine, name.name));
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

    /// Whether `table` has an index named `name`.
    pub(super) fn has_index(&self, table: &TableState<M>, name: &str) -> bool {
        table
            .indexes
            .iter()
            .any(|index| index.is(self.engine, name))
    }

    /// Whether `table` has a unique constraint named `name`.
    pub(super) fn has_unique(&self, table: &TableState<M>, name: &str) -> bool {
        table
            .constraints
            .iter()
            .any(|constraint| constraint.is_index(self.engine, name))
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
