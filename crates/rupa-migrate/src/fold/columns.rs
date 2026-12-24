//! Steps that add, rename and drop columns, and what each engine does to
//! keys and indexes with them.

use rupa_core::schema::{ColumnDef, ColumnDefault, TypeRef};
use rupa_sql::RenderError;

use super::index::{Dependence, IndexState};
use super::names::{self, Name, Space};
use super::parts::{ColumnState, ForeignKeyState, Form, KeyKind, Origin, TypeUse, Value};
use super::state::Scope;
use super::tables::references;
use super::{FoldErrorKind, expression, spell};
use crate::{DatabaseColumn, DatabaseIndexPart, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn add_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return self.stray_column(by, table, def);
        };
        let state = self.column_state(by, def)?;

        self.put_column(at, state)?;

        if def.unique {
            self.unnamed_unique(by, at, vec![def.name.to_owned()], Vec::new());
        }

        Ok(())
    }

    /// Adds the column `state` to the table `at`.
    pub(super) fn put_column(
        &mut self,
        at: usize,
        state: ColumnState<M>,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = Name::member(Space::Column, &state.column.name);
        let existing = self.find_column(at, name.name);

        self.fresh(
            existing.map(|c| &self.tables[at].columns[c].made),
            Scope::Table(at),
            name,
        )?;

        if let Some(column) = existing {
            self.tables[at].columns.remove(column);
        }

        self.unbury(Scope::Table(at), name);
        self.tables[at].columns.push(state);
        self.take_enums(at);
        self.own_sequence(at, self.tables[at].columns.len() - 1);

        Ok(())
    }

    /// Drops a column, and with it the keys and indexes that name it, also
    /// when no step made the column itself.
    pub(super) fn drop_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        column: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        self.keep_enums(table);

        let Some(at) = self.table(table)? else {
            self.drop_stray_column(table, column);
            self.marks.drop_member(self.engine, table, column);

            return Ok(());
        };
        let position = self.column(at, column)?;
        let engine = self.engine;
        let mysql = engine == Engine::MySql;

        self.marks.drop_member(engine, table, column);

        let state = &mut self.tables[at];
        let same = |name: &str| names::same(engine, Space::Column, name, column);
        let names_it = |columns: &[String]| columns.iter().any(|c| same(c));

        state.foreign_keys.retain(|own| !names_it(&own.key.columns));

        if mysql {
            for key in state
                .constraints
                .iter_mut()
                .filter(|constraint| constraint.kind.is_indexed())
            {
                key.columns.retain(|c| !same(c));
            }

            for index in &mut state.indexes {
                index.index.parts.retain(|part| match part {
                    DatabaseIndexPart::Column(column)
                    | DatabaseIndexPart::Prefix { column, .. } => !same(column),
                    _ => true,
                });
            }
        }

        let constraints: Vec<_> = state
            .constraints
            .extract_if(.., |constraint| {
                names_it(&constraint.columns)
                    || names_it(&constraint.included)
                    || (mysql && constraint.columns.is_empty() && constraint.kind.is_indexed())
            })
            .filter_map(|constraint| Some((constraint.kind, constraint.name?, constraint.made)))
            .collect();
        let indexes: Vec<_> = state
            .indexes
            .extract_if(.., |index| {
                if mysql {
                    index.index.parts.is_empty()
                } else {
                    index.depends(engine, same).is_some()
                }
            })
            .collect();
        let certain =
            |index: &IndexState<M>| index.depends(engine, same) != Some(Dependence::Likely);

        for index in &indexes {
            state
                .constraints
                .retain(|own| own.kind != KeyKind::Exclusion || !own.is(engine, &index.index.name));
        }

        for (kind, name, made) in &constraints {
            let name = Name::member(self.constraint_space(*kind), name);

            self.bury(Scope::Table(at), name, self.dropped_along(by, made));
        }

        for index in &indexes {
            if let Some((scope, name)) = self.index_scope(table, Some(at), &index.index.name) {
                let end = self
                    .dropped_along(by, &index.made)
                    .filter(|_| certain(index));

                self.bury(scope, name, end);
            }
        }

        self.retire_implicit(at);
        self.drop_references(table, names_it);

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
        table: Name<'_>,
        from: &str,
        to: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        self.keep_enums(table);

        let Some(at) = self.table(table)? else {
            self.rename_stray_column(table, from, to);
            self.marks.rename_member(self.engine, table, from, to);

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

        self.reader.renamed_column(table, from, to);
        self.marks.rename_member(engine, table, from, to);

        for state in &mut self.tables {
            let own = state.name().is(engine, table);

            for ForeignKeyState { key, .. } in &mut state.foreign_keys {
                if references(engine, key, table) {
                    key.references.iter_mut().for_each(rename);
                }

                if own {
                    key.columns.iter_mut().for_each(rename);
                }
            }
        }

        let state = &mut self.tables[at];

        for constraint in &mut state.constraints {
            constraint.columns.iter_mut().for_each(rename);
            constraint.included.iter_mut().for_each(rename);
        }

        for index in &mut state.indexes {
            index.rename_column(engine, from, to)?;
        }

        for column in &mut state.columns {
            if let Value::Expression(text) = &mut column.value
                && engine != Engine::MySql
            {
                *text = expression::renamed_on(engine, text, from, to);
            }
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

        self.take_enums(at);
        self.unbury(scope, target);

        if !self.same(Space::Column, from, to) {
            self.bury(
                scope,
                Name::member(Space::Column, from),
                self.end(by, Some(to)),
            );
        }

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
        let bits = self.unnamed_bits(def.ty);

        self.hear_column(def);

        Ok(ColumnState {
            made: self.made(by),
            origin: Origin::Step,
            column,
            uses,
            bits,
            value: Value::Planned(match def.default {
                Some(ColumnDefault::Sql(text) | ColumnDefault::Verbatim(text)) => Some(text),
                _ => None,
            }),
            sequences: Vec::new(),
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
            used.ty = self.known_as(self.canonical(used.ty.ty())).into();

            if let Some(labels) = self.labels_of(used.ty.ty()) {
                used.labels = labels.map(str::to_owned).collect();
            }
        }

        let written = spell::named(def.ty)
            .is_some_and(|(form, named)| form == Form::One && named.is_by_name());
        let uses = uses.filter(|used| !written || self.find_type(used.ty.ty()).is_some());
        let column = spell::column(self.engine, def, uses.as_ref())?;

        Ok((column, uses))
    }

    /// Refuses the type `name` if a certain step dropped or renamed it, unless
    /// it is that of the rows of a relation now.
    pub(super) fn not_gone(&self, name: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        let relation = Name {
            space: Space::Table,
            ..name
        };

        if self.find_table(relation).is_some() || self.is_beside(relation) {
            return Ok(());
        }

        match self.graves.find(self.engine, name).flatten() {
            Some(end) if end.since == self.epoch && !self.aliased(name) => {
                Err(end.refuse(self.object(Scope::Database, name)))
            }
            _ => Ok(()),
        }
    }

    /// Refuses a PostgreSQL column of a type a certain step dropped or
    /// renamed, and notes one of a type no step made. The other engines
    /// have no types of their own, so a column needs none, unless it only
    /// names one. That may be any type the database has, so it isn't noted.
    pub(super) fn type_used(&mut self, def: &ColumnDef) -> Result<(), FoldErrorKind<M>> {
        if let Some((_, named)) = spell::named(def.ty)
            && named.is_by_name()
            && let Some(name) = named.name
        {
            let name = self.known_as(self.canonical(TypeRef::from(name).into()));

            return match self.find_type(name) {
                Some(_) => Ok(()),
                None => self.not_gone(name),
            };
        }

        let Some(used) = spell::uses(def)
            .filter(|used| self.engine == Engine::Postgres && used.form != Form::Set)
        else {
            return Ok(());
        };
        let name = self.canonical(used.name());

        self.resolve(self.find_type(name), Scope::Database, name)
            .map(drop)
    }
}
