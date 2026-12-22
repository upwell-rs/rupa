//! Steps that create, rename and drop tables and their columns, and what
//! each engine does to keys and indexes with them.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, ConstraintKind, Table};

use super::names::{self, Space};
use super::state::{ColumnState, TableState, table_object};
use super::{FoldErrorKind, SchemaObject, spell};
use crate::{DatabaseIndexPart, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn create_table(&mut self, by: &M, table: &Table) -> Result<(), FoldErrorKind<M>> {
        let existing = self.find_table(table.table);
        let mut columns = Vec::with_capacity(table.columns.len());

        self.fresh(existing.map(|at| &self.tables[at].made), || {
            table_object(table.table)
        })?;

        for foreign_key in &table.foreign_keys {
            let references = foreign_key.references;

            if references.table != table.table {
                self.referenced(references.table, references.columns)?;
            }
        }

        for def in &table.columns {
            let mut state = self.column_state(by, def)?;

            state.column.nullable &= !table.primary_key.contains(&def.name);
            columns.push(state);
        }

        if let Some(at) = existing {
            self.tables.remove(at);
        }

        self.unbury(&table_object(table.table));
        self.tables.push(TableState {
            made: self.made(by),
            schema: table.table.schema.map(str::to_owned),
            name: table.table.name.to_owned(),
            columns,
            primary_key: table.primary_key.iter().map(|&c| c.to_owned()).collect(),
            foreign_keys: Vec::new(),
            constraints: Vec::new(),
            indexes: Vec::new(),
            comment: spell::comment(self.engine, table.comment),
        });

        self.create_keys(by, self.tables.len() - 1, table)
    }

    pub(super) fn drop_table(&mut self, by: &M, table: TableRef) -> Result<(), FoldErrorKind<M>> {
        if let Some(at) = self.table(table)? {
            self.tables.remove(at);
            self.bury(table_object(table), by, None);
        }

        Ok(())
    }

    pub(super) fn rename_table(
        &mut self,
        by: &M,
        table: TableRef,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let renamed = TableRef { name: to, ..table };
        let existing = self.find_table(renamed).filter(|&other| other != at);
        let old_prefix = names::mysql_foreign_key_prefix(table.name);
        let new_prefix = names::mysql_foreign_key_prefix(to);

        self.fresh(existing.map(|other| &self.tables[other].made), || {
            table_object(renamed)
        })?;

        for state in &mut self.tables {
            for key in &mut state.foreign_keys {
                if key.schema.as_deref() == table.schema
                    && names::same(self.engine, Space::Table, &key.table, table.name)
                {
                    to.clone_into(&mut key.table);
                }
            }
        }

        if self.engine == Engine::MySql {
            for key in &mut self.tables[at].foreign_keys {
                if let Some(number) = key
                    .name
                    .as_deref()
                    .and_then(|n| n.strip_prefix(&old_prefix))
                {
                    key.name = Some(format!("{new_prefix}{number}"));
                }
            }
        }

        to.clone_into(&mut self.tables[at].name);

        if let Some(other) = existing {
            self.tables.remove(other);
        }

        self.unbury(&table_object(renamed));
        self.bury(table_object(table), by, Some(to));

        Ok(())
    }

    pub(super) fn add_column(
        &mut self,
        by: &M,
        table: TableRef,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let existing = self.find_column(at, def.name);
        let state = self.column_state(by, def)?;

        self.fresh(existing.map(|c| &self.tables[at].columns[c].made), || {
            self.column_object(at, def.name)
        })?;

        if let Some(column) = existing {
            self.tables[at].columns.remove(column);
        }

        self.unbury(&self.column_object(at, def.name));
        self.tables[at].columns.push(state);

        if def.unique {
            self.column_unique(by, at, def.name);
        }

        Ok(())
    }

    pub(super) fn drop_column(
        &mut self,
        by: &M,
        table: TableRef,
        column: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let Some(position) = self.column(at, column)? else {
            return Ok(());
        };
        let object = self.column_object(at, column);
        let engine = self.engine;
        let state = &mut self.tables[at];
        let same = |name: &str| names::same(engine, Space::Column, name, column);

        state.columns.remove(position);
        state
            .foreign_keys
            .retain(|key| !key.columns.iter().any(|c| same(c)));

        if engine == Engine::MySql {
            state.primary_key.retain(|c| !same(c));

            for constraint in &mut state.constraints {
                constraint.columns.retain(|c| !same(c));
            }

            state.constraints.retain(|constraint| {
                constraint.kind == ConstraintKind::Check || !constraint.columns.is_empty()
            });

            for index in &mut state.indexes {
                index.index.parts.retain(|part| !indexes(part, same));
            }

            state.indexes.retain(|index| !index.index.parts.is_empty());
        } else {
            if state.primary_key.iter().any(|c| same(c)) {
                state.primary_key.clear();
            }

            state
                .constraints
                .retain(|constraint| !constraint.columns.iter().any(|c| same(c)));

            state
                .indexes
                .retain(|index| !index.index.parts.iter().any(|part| indexes(part, same)));
        }

        self.bury(object, by, None);

        Ok(())
    }

    pub(super) fn rename_column(
        &mut self,
        by: &M,
        table: TableRef,
        from: &'static str,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let Some(position) = self.column(at, from)? else {
            return Ok(());
        };
        let existing = self.find_column(at, to).filter(|&other| other != position);
        let engine = self.engine;
        let rename = |name: &mut String| {
            if names::same(engine, Space::Column, name, from) {
                to.clone_into(name);
            }
        };

        self.fresh(existing.map(|c| &self.tables[at].columns[c].made), || {
            self.column_object(at, to)
        })?;

        for state in &mut self.tables {
            let own = state.schema.as_deref() == table.schema
                && names::same(engine, Space::Table, &state.name, table.name);

            for key in &mut state.foreign_keys {
                if key.schema.as_deref() == table.schema
                    && names::same(engine, Space::Table, &key.table, table.name)
                {
                    key.references.iter_mut().for_each(rename);
                }

                if own {
                    key.columns.iter_mut().for_each(rename);
                }
            }
        }

        let object = self.column_object(at, from);
        let state = &mut self.tables[at];

        to.clone_into(&mut state.columns[position].column.name);
        state.primary_key.iter_mut().for_each(rename);

        for constraint in &mut state.constraints {
            constraint.columns.iter_mut().for_each(rename);
        }

        for index in &mut state.indexes {
            for part in &mut index.index.parts {
                if let DatabaseIndexPart::Column(name) = part {
                    rename(name);
                }
            }
        }

        self.unbury(&self.column_object(at, to));
        self.bury(object, by, Some(to));

        Ok(())
    }

    /// A planned column, after checking the type it uses.
    pub(super) fn column_state(
        &mut self,
        by: &M,
        def: &ColumnDef,
    ) -> Result<ColumnState<M>, FoldErrorKind<M>> {
        self.type_used(def.ty)?;

        Ok(ColumnState {
            made: self.made(by),
            column: spell::column(self.engine, def)?,
            uses: spell::uses(def.ty),
        })
    }

    /// Refuses a PostgreSQL column of a type a certain step dropped or
    /// renamed, and notes one of a type no step made. The other engines
    /// have no types of their own, so a column needs none.
    pub(super) fn type_used(&mut self, ty: ColumnType) -> Result<(), FoldErrorKind<M>> {
        let Some(used) = spell::uses(ty).filter(|_| self.engine == Engine::Postgres) else {
            return Ok(());
        };
        let found = self.types.iter().position(|state| {
            state.schema == used.schema && self.same(Space::Type, &state.name, &used.name)
        });

        self.resolve(found, || SchemaObject::Type {
            schema: used.schema,
            name: used.name,
        })?;

        Ok(())
    }

    /// Checks that the referenced table and its `columns` live.
    fn referenced(
        &mut self,
        table: TableRef,
        columns: &[&'static str],
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };

        for column in columns {
            self.column(at, column)?;
        }

        Ok(())
    }

    /// The position of column `name` of table `at`, if it lives.
    pub(super) fn find_column(&self, at: usize, name: &str) -> Option<usize> {
        self.tables[at]
            .columns
            .iter()
            .position(|state| self.same(Space::Column, &state.column.name, name))
    }

    /// Column `name` of table `at`.
    pub(super) fn column_object(&self, at: usize, name: &str) -> SchemaObject {
        SchemaObject::Column {
            table: self.tables[at].name.clone(),
            column: name.to_owned(),
        }
    }
}

/// Whether `part` indexes a column `same` names.
fn indexes(part: &DatabaseIndexPart, same: impl Fn(&str) -> bool) -> bool {
    match part {
        DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } => {
            same(column)
        }
        _ => false,
    }
}
