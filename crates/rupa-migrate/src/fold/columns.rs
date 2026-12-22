//! Steps that add, rename and drop columns, and what each engine does to
//! keys and indexes with them.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ConstraintKind};
use rupa_sql::RenderError;

use super::names::{self, Name, Space};
use super::parts::{ColumnState, Form, TypeUse};
use super::state::Scope;
use super::tables::references;
use super::{FoldErrorKind, spell};
use crate::{DatabaseColumn, DatabaseIndexPart, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn add_column(
        &mut self,
        by: &M,
        table: TableRef,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return self.stray_column(by, table, def);
        };
        let existing = self.find_column(at, def.name);
        let state = self.column_state(by, def)?;

        self.fresh(
            existing.map(|c| &self.tables[at].columns[c].made),
            Scope::Table(at),
            Name::member(Space::Column, def.name),
        )?;

        if let Some(column) = existing {
            self.tables[at].columns.remove(column);
        }

        self.unbury(Scope::Table(at), Name::member(Space::Column, def.name));
        self.tables[at].columns.push(state);

        if def.unique {
            self.column_unique(by, at, def.name);
        }

        Ok(())
    }

    /// Drops a column, and with it the keys and indexes that name it, also
    /// when no step made the column itself.
    pub(super) fn drop_column(
        &mut self,
        by: &M,
        table: TableRef,
        column: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            self.drop_stray_column(table, column);

            return Ok(());
        };
        let position = self.column(at, column)?;
        let engine = self.engine;
        let mysql = engine == Engine::MySql;
        let state = &mut self.tables[at];
        let same = |name: &str| names::same(engine, Space::Column, name, column);
        let names_it = |columns: &[String]| columns.iter().any(|c| same(c));

        state.foreign_keys.retain(|key| !names_it(&key.columns));

        if mysql {
            state.primary_key.retain(|c| !same(c));
        } else if names_it(&state.primary_key) {
            state.primary_key.clear();
        }

        if mysql {
            for unique in state
                .constraints
                .iter_mut()
                .filter(|constraint| constraint.kind == ConstraintKind::Unique)
            {
                unique.columns.retain(|c| !same(c));
            }

            for index in &mut state.indexes {
                index.index.parts.retain(
                    |part| !matches!(part, DatabaseIndexPart::Column(column) if same(column)),
                );
            }
        }

        let constraints: Vec<_> = state
            .constraints
            .extract_if(.., |constraint| {
                names_it(&constraint.columns)
                    || (mysql
                        && constraint.columns.is_empty()
                        && constraint.kind == ConstraintKind::Unique)
            })
            .filter_map(|constraint| Some((constraint.kind, constraint.name?, constraint.made)))
            .collect();
        let indexes: Vec<_> = state
            .indexes
            .extract_if(.., |index| {
                if mysql {
                    index.index.parts.is_empty()
                } else {
                    index
                        .planned
                        .as_ref()
                        .is_some_and(|planned| planned.names(same))
                }
            })
            .collect();

        for (kind, name, made) in &constraints {
            let name = Name::member(self.constraint_space(*kind), name);

            self.bury(Scope::Table(at), name, self.dropped_along(by, made));
        }

        for index in &indexes {
            if let Some((scope, name)) = self.index_scope(table, Some(at), &index.index.name) {
                self.bury(scope, name, self.dropped_along(by, &index.made));
            }
        }

        self.retire_implicit(at);

        if let Some(position) = position {
            self.tables[at].columns.remove(position);
            self.bury(
                Scope::Table(at),
                Name::member(Space::Column, column),
                self.end(by, None),
            );
        }

        Ok(())
    }

    /// Renames a column, and wherever a key or index names it, also when no
    /// step made the column itself.
    pub(super) fn rename_column(
        &mut self,
        by: &M,
        table: TableRef,
        from: &'static str,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            self.rename_stray_column(table, from, to);

            return Ok(());
        };
        let position = self.column(at, from)?;
        let existing = self
            .find_column(at, to)
            .filter(|&other| Some(other) != position);
        let scope = Scope::Table(at);
        let target = Name::member(Space::Column, to);
        let engine = self.engine;
        let rename = |name: &mut String| {
            if names::same(engine, Space::Column, name, from) {
                to.clone_into(name);
            }
        };

        self.fresh(
            existing.map(|c| &self.tables[at].columns[c].made),
            scope,
            target,
        )?;

        for state in &mut self.tables {
            let own = state.name().is(engine, table.into());

            for key in &mut state.foreign_keys {
                if references(engine, key, table) {
                    key.references.iter_mut().for_each(rename);
                }

                if own {
                    key.columns.iter_mut().for_each(rename);
                }
            }
        }

        let state = &mut self.tables[at];

        state.primary_key.iter_mut().for_each(rename);

        for constraint in &mut state.constraints {
            constraint.columns.iter_mut().for_each(rename);
        }

        for index in &mut state.indexes {
            index.rename_column(engine, from, to)?;
        }

        if let Some(position) = position {
            state.columns[position].rename(to);
        }

        if let Some(other) = existing {
            state.columns.remove(other);
        }

        if position.is_none() {
            self.bury(scope, target, None);

            return Ok(());
        }

        self.unbury(scope, target);
        self.bury(
            scope,
            Name::member(Space::Column, from),
            self.end(by, Some(to)),
        );

        Ok(())
    }

    /// A planned column, after checking the type it uses.
    pub(super) fn column_state(
        &mut self,
        by: &M,
        def: &ColumnDef,
    ) -> Result<ColumnState<M>, FoldErrorKind<M>> {
        self.type_used(def)?;

        let (column, uses) = self.described(def)?;

        Ok(ColumnState {
            made: self.made(by),
            column,
            uses,
        })
    }

    /// `def` as the engine reports it, and the type it uses, by the
    /// name the steps know it by and with the labels an enum has by now.
    pub(super) fn described(
        &self,
        def: &ColumnDef,
    ) -> Result<(DatabaseColumn, Option<TypeUse>), RenderError> {
        let mut uses = spell::uses(def);

        if let Some(used) = &mut uses {
            used.ty = self.known_as(used.ty);

            if let Some(labels) = self.labels(used.ty) {
                used.labels = labels;
            }
        }

        let column = spell::column(self.engine, def, uses.as_ref())?;

        Ok((column, uses))
    }

    /// Refuses a PostgreSQL column of a type a certain step dropped or
    /// renamed, and notes one of a type no step made. The other engines
    /// have no types of their own, so a column needs none.
    pub(super) fn type_used(&mut self, def: &ColumnDef) -> Result<(), FoldErrorKind<M>> {
        let Some(used) = spell::uses(def)
            .filter(|used| self.engine == Engine::Postgres && used.form != Form::Set)
        else {
            return Ok(());
        };
        let name = used.name();

        self.resolve(self.find_type(name), Scope::Database, name)
            .map(drop)
    }
}
