//! Steps that create, rename and drop tables.

use rupa_core::schema::Table;

use super::generated::planned_key;
use super::names::{Name, Space};
use super::parts::{ColumnState, ConstraintState, ForeignKeyState, TableState};
use super::state::Scope;
use super::{FoldErrorKind, Graves, Mode, spell};
use crate::{DatabaseForeignKey, Engine};

impl<M: Clone> super::Context<M> {
    pub(super) fn create_table(&mut self, by: &M, table: &Table) -> Result<(), FoldErrorKind<M>> {
        let name = self.table_name(table.table);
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

            let referenced = self.table_name(references.table);

            if !self.is_itself(name, referenced) {
                self.referenced(referenced, references.columns)?;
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

        let comment = spell::comment(self.engine, table.comment);

        self.put_table(by, name, columns, comment, None);
        self.create_keys(by, table, constraints);

        Ok(())
    }

    /// Adds the table `name`, without its keys, in place of what had its
    /// name.
    pub(super) fn put_table(
        &mut self,
        by: &M,
        name: Name<'_>,
        columns: Vec<ColumnState<M>>,
        comment: Option<String>,
        docs: Option<String>,
    ) {
        if let Some(at) = self.find_table(name) {
            self.tables.remove(at);
        }

        self.forget_strays(name);
        self.marks.forget(self.engine, name);
        self.forget_aside(name);
        self.unbury(Scope::Database, name);
        self.tables.push(TableState {
            made: self.made(by),
            schema: name.schema.map(str::to_owned),
            name: name.name.to_owned(),
            columns,
            foreign_keys: Vec::new(),
            constraints: Vec::new(),
            indexes: Vec::new(),
            comment,
            docs,
            graves: Graves::new(),
        });

        let at = self.tables.len() - 1;

        self.take_enums(at);

        for column in 0..self.tables[at].columns.len() {
            self.own_sequence(at, column);
        }
    }

    /// Whether `other` is the table `name` that is being created. When
    /// checking, it may be with a schema and without one.
    pub(super) fn is_itself(&self, name: Name<'_>, other: Name<'_>) -> bool {
        other.is(self.engine, name) || (self.mode == Mode::Check && other.may_be(self.engine, name))
    }

    /// The keys of the table just created: its checks, whose names
    /// PostgreSQL keeps from the keys it names, then its primary key, unique
    /// columns, unique constraints and foreign keys.
    fn create_keys(&mut self, by: &M, table: &Table, constraints: Vec<ConstraintState<M>>) {
        let at = self.tables.len() - 1;
        let (checks, uniques): (Vec<_>, Vec<_>) = constraints
            .into_iter()
            .partition(|constraint| !constraint.kind.is_indexed());

        for check in checks {
            self.push_constraint(at, check);
        }

        if !table.primary_key.is_empty() {
            let columns = table.primary_key.iter().map(|&c| c.to_owned()).collect();

            self.primary_key(by, at, None, columns, Vec::new());
        }

        for def in table.columns.iter().filter(|def| def.unique) {
            self.unnamed_unique(by, at, vec![def.name.to_owned()], Vec::new());
        }

        for unique in uniques {
            self.push_constraint(at, unique);
        }

        for foreign_key in &table.foreign_keys {
            self.foreign_key(by, at, planned_key(self, foreign_key));
        }
    }

    /// Drops a table, and with it its indexes, and on PostgreSQL the foreign
    /// keys onto it, which `CASCADE` drops and nothing else lets go.
    pub(super) fn drop_table(&mut self, by: &M, table: Name<'_>) -> Result<(), FoldErrorKind<M>> {
        self.keep_enums(table);

        let found = self.table(table)?;

        self.drop_triggers(by, table);
        self.marks.drop(self.engine, table);

        let Some(at) = found else {
            self.forget_strays(table);

            return Ok(());
        };
        let dropped = self.tables.remove(at);

        self.bury(Scope::Database, table, self.end(by, None));
        self.drop_references(table, |_| true);

        for index in &dropped.indexes {
            if let Some((scope, name)) = self.index_scope(table, None, &index.index.name) {
                self.bury(scope, name, self.dropped_along(by, &index.made));
            }
        }

        Ok(())
    }

    /// Drops the foreign keys onto columns of `table` that `which` picks, on
    /// PostgreSQL.
    pub(super) fn drop_references(&mut self, table: Name<'_>, which: impl Fn(&[String]) -> bool) {
        let engine = self.engine;

        if engine != Engine::Postgres {
            return;
        }

        for other in &mut self.tables {
            other
                .foreign_keys
                .retain(|own| !(references(engine, &own.key, table) && which(&own.key.references)));
        }
    }

    /// Renames a table, or moves it to another schema.
    pub(super) fn rename_table(
        &mut self,
        by: &M,
        table: Name<'_>,
        renamed: Name<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        let at = self.table(table)?;
        let to = renamed.name;
        let existing = self.find_table(renamed).filter(|&other| Some(other) != at);
        let engine = self.engine;

        self.touch(renamed);
        self.fresh(
            existing.map(|other| &self.tables[other].made),
            Scope::Database,
            renamed,
        )?;

        self.keep_enums(table);
        self.rename_strays(table, renamed);
        self.marks.rename(engine, table, renamed);
        self.reader.renamed(engine, self.mode, table, renamed);

        for ForeignKeyState { key, .. } in self.tables.iter_mut().flat_map(|t| &mut t.foreign_keys)
        {
            if references(engine, key, table) {
                to.clone_into(&mut key.table);
                key.schema = renamed.schema.map(str::to_owned);
            }
        }

        let Some(at) = at else {
            if let Some(other) = existing {
                self.tables.remove(other);
            }

            self.replace_marks(renamed);
            self.bury(Scope::Database, renamed, None);

            return Ok(());
        };

        match engine {
            Engine::Postgres => {}
            Engine::MySql => self.tables[at].rename_numbered(to),
            Engine::Sqlite => {
                for index in &mut self.tables[at].indexes {
                    index.rename_table(table.name, to);
                }
            }
        }

        to.clone_into(&mut self.tables[at].name);
        self.tables[at].schema = renamed.schema.map(str::to_owned);

        if let Some(other) = existing {
            self.tables.remove(other);
        }

        self.unbury(Scope::Database, renamed);
        self.bury(Scope::Database, table, self.moved(by, table, renamed));

        if let Some(at) = self.find_table(renamed) {
            self.take_enums(at);
        }

        self.replace_marks(renamed);

        Ok(())
    }

    /// Checks that the referenced table and its `columns` live. SQLite
    /// creates a foreign key to a table that doesn't exist.
    pub(super) fn referenced(
        &mut self,
        name: Name<'_>,
        columns: &[&str],
    ) -> Result<(), FoldErrorKind<M>> {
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
pub(super) fn references(engine: Engine, key: &DatabaseForeignKey, table: Name<'_>) -> bool {
    let referenced = Name {
        space: Space::Table,
        schema: key.schema.as_deref(),
        name: &key.table,
    };

    referenced.is(engine, table)
}
