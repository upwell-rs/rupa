//! Steps that create, rename and drop tables.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ConstraintKind, Table};

use super::names::{self, Name, Space};
use super::parts::{ConstraintState, TableState};
use super::state::Scope;
use super::{FoldErrorKind, Graves, spell};
use crate::{DatabaseForeignKey, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn create_table(&mut self, by: &M, table: &Table) -> Result<(), FoldErrorKind<M>> {
        let name = Name::from(table.table);
        let existing = self.find_table(name);
        let mut columns = Vec::with_capacity(table.columns.len());
        let mut constraints = Vec::with_capacity(table.constraints.len());

        self.touch(name);
        self.fresh(
            existing.map(|at| &self.tables[at].made),
            Scope::Database,
            name,
        )?;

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

        for constraint in &table.constraints {
            constraints.push(self.constraint_state(by, table.table, constraint)?);
        }

        if let Some(at) = existing {
            self.tables.remove(at);
        }

        self.forget_strays(table.table);
        self.unbury(Scope::Database, name);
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
            graves: Graves::new(),
        });
        self.create_keys(by, table, constraints);

        Ok(())
    }

    /// The keys of the table just created: its checks, whose names
    /// PostgreSQL keeps from the keys it names, then its unique columns,
    /// unique constraints and foreign keys.
    fn create_keys(&mut self, by: &M, table: &Table, constraints: Vec<ConstraintState<M>>) {
        let at = self.tables.len() - 1;
        let (checks, uniques): (Vec<_>, Vec<_>) = constraints
            .into_iter()
            .partition(|constraint| constraint.kind == ConstraintKind::Check);

        for check in checks {
            self.push_constraint(at, check);
        }

        for def in table.columns.iter().filter(|def| def.unique) {
            self.column_unique(by, at, def.name);
        }

        for unique in uniques {
            self.push_constraint(at, unique);
        }

        for foreign_key in &table.foreign_keys {
            self.foreign_key(by, at, foreign_key);
        }
    }

    /// Drops a table, and with it its indexes.
    pub(super) fn drop_table(&mut self, by: &M, table: TableRef) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            self.forget_strays(table);

            return Ok(());
        };
        let dropped = self.tables.remove(at);

        self.bury(Scope::Database, table.into(), self.end(by, None));

        for index in &dropped.indexes {
            if let Some((scope, name)) = self.index_scope(table, None, &index.index.name) {
                self.bury(scope, name, self.dropped_along(by, &index.made));
            }
        }

        Ok(())
    }

    pub(super) fn rename_table(
        &mut self,
        by: &M,
        table: TableRef,
        to: &'static str,
    ) -> Result<(), FoldErrorKind<M>> {
        let at = self.table(table)?;
        let renamed = Name::from(TableRef { name: to, ..table });
        let existing = self.find_table(renamed).filter(|&other| Some(other) != at);
        let engine = self.engine;
        let old_prefix = names::mysql_foreign_key_prefix(table.name);
        let new_prefix = names::mysql_foreign_key_prefix(to);

        self.touch(renamed);
        self.fresh(
            existing.map(|other| &self.tables[other].made),
            Scope::Database,
            renamed,
        )?;

        self.rename_strays(table, to);

        for key in self.tables.iter_mut().flat_map(|t| &mut t.foreign_keys) {
            if references(engine, key, table) {
                to.clone_into(&mut key.table);
            }
        }

        let Some(at) = at else {
            if let Some(other) = existing {
                self.tables.remove(other);
            }

            self.bury(Scope::Database, renamed, None);

            return Ok(());
        };

        if engine == Engine::MySql {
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

        self.unbury(Scope::Database, renamed);
        self.bury(Scope::Database, table.into(), self.end(by, Some(to)));

        Ok(())
    }

    /// Checks that the referenced table and its `columns` live. SQLite
    /// creates a foreign key to a table that doesn't exist.
    fn referenced(
        &mut self,
        table: TableRef,
        columns: &[&'static str],
    ) -> Result<(), FoldErrorKind<M>> {
        let name = Name::from(table);

        if self.engine == Engine::Sqlite {
            return Ok(());
        }

        let Some(at) = self.resolve(self.find_table(name), Scope::Database, name)? else {
            return Ok(());
        };

        for column in columns {
            self.column(at, column)?;
        }

        Ok(())
    }
}

/// Whether `key` references `table` on `engine`.
pub(super) fn references(engine: Engine, key: &DatabaseForeignKey, table: TableRef) -> bool {
    let referenced = Name {
        space: Space::Table,
        schema: key.schema.as_deref(),
        name: &key.table,
    };

    referenced.is(engine, table.into())
}
