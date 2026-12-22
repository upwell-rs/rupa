//! Steps on the keys, indexes and comments of a table.

use rupa_core::dialect::DynDialect;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, Constraint, ConstraintKind, Index, Table};
use rupa_sql::ddl::IndexKeyText;

use super::names::Space;
use super::state::{ConstraintState, IndexState, Named};
use super::{FoldErrorKind, SchemaObject, spell};
use crate::{DatabaseIndex, DatabaseIndexPart, Engine};

impl<M: Clone> super::Context<M> {
    /// The unique columns, constraints and foreign keys of the table `at`,
    /// which `table` created.
    pub(super) fn create_keys(
        &mut self,
        by: &M,
        at: usize,
        table: &Table,
    ) -> Result<(), FoldErrorKind<M>> {
        for def in table.columns.iter().filter(|def| def.unique) {
            self.column_unique(by, at, def.name);
        }

        for constraint in &table.constraints {
            self.push_constraint(by, at, constraint);
        }

        for foreign_key in &table.foreign_keys {
            self.foreign_key(by, at, foreign_key);
        }

        Ok(())
    }

    pub(super) fn create_index(&mut self, by: &M, index: &Index) -> Result<(), FoldErrorKind<M>> {
        let (parts, predicate) =
            rupa_sql::ddl::index_key_text(index, &DynDialect::new(self.engine.dialect()))?;
        let parts = parts
            .into_iter()
            .map(|part| match part {
                IndexKeyText::Column(column) => DatabaseIndexPart::Column(column.to_owned()),
                IndexKeyText::Expression(text) => DatabaseIndexPart::Expression(text),
            })
            .collect();
        let made = self.made(by);
        let Some(at) = self.table(index.table)? else {
            return Ok(());
        };

        self.fresh(self.index_made(at, index.name), || {
            self.index_object(at, index.name)
        })?;

        for column in index.columns() {
            self.column(at, column.name)?;
        }

        self.unbury(&self.index_object(at, index.name));
        self.tables[at].indexes.push(IndexState {
            made,
            index: DatabaseIndex {
                unique: index.unique,
                predicate,
                ..DatabaseIndex::new(index.name, parts)
            },
            implicit: false,
        });
        self.retire_implicit(at);

        Ok(())
    }

    /// Drops index `name`, or on MySQL the unique constraint, which is an
    /// index there.
    pub(super) fn drop_index(
        &mut self,
        by: &M,
        table: TableRef,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let state = &self.tables[at];
        let index = state
            .indexes
            .iter()
            .position(|index| self.same(Space::Key, &index.index.name, name));
        let unique = state.constraints.iter().position(|constraint| {
            constraint.kind == ConstraintKind::Unique
                && self.same(Space::Key, &constraint.named.name, name)
        });
        let object = self.index_object(at, name);

        match (index, unique) {
            (Some(index), _) => {
                self.tables[at].indexes.remove(index);
            }
            (None, Some(unique)) if self.engine == Engine::MySql => {
                self.tables[at].constraints.remove(unique);
            }
            _ => {
                self.resolve(None::<()>, || object)?;

                return Ok(());
            }
        }

        self.bury(object, by, None);

        Ok(())
    }

    pub(super) fn add_constraint(
        &mut self,
        by: &M,
        table: TableRef,
        constraint: &Constraint,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let name = constraint.name();

        let made = match constraint.kind() {
            ConstraintKind::Unique => self.index_made(at, name),
            ConstraintKind::Check => None,
        };

        self.fresh(
            made.or(self.constraint_made(at, name, constraint.kind())),
            || self.constraint_object(at, name),
        )?;

        if let Constraint::Unique(unique) = constraint {
            for column in &unique.columns {
                self.column(at, column.name)?;
            }
        }

        self.unbury(&self.constraint_object(at, name));
        self.push_constraint(by, at, constraint);
        self.retire_implicit(at);

        Ok(())
    }

    pub(super) fn drop_constraint(
        &mut self,
        by: &M,
        table: TableRef,
        name: &str,
        kind: ConstraintKind,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let found = self.tables[at].constraints.iter().position(|constraint| {
            constraint.kind == kind && self.same(Space::Key, &constraint.named.name, name)
        });
        let object = self.constraint_object(at, name);

        if let Some(position) = self.resolve(found, || object.clone())? {
            self.tables[at].constraints.remove(position);
            self.bury(object, by, None);
        }

        Ok(())
    }

    pub(super) fn comment_table(
        &mut self,
        table: TableRef,
        comment: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        if let Some(at) = self.table(table)? {
            self.tables[at].comment = spell::comment(self.engine, comment);
        }

        Ok(())
    }

    /// Sets a column's comment. MySQL restates the whole column from `def`.
    pub(super) fn comment_column(
        &mut self,
        table: TableRef,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let Some(position) = self.column(at, def.name)? else {
            return Ok(());
        };
        let keyed = self.tables[at]
            .primary_key
            .iter()
            .any(|key| self.same(Space::Column, key, def.name));
        let restated = if self.engine == Engine::MySql {
            Some((spell::column(self.engine, def)?, spell::uses(def.ty)))
        } else {
            None
        };
        let state = &mut self.tables[at].columns[position];

        match restated {
            Some((mut column, uses)) => {
                column.nullable &= !keyed;
                state.column = column;
                state.uses = uses;
            }
            None => state.column.comment = spell::comment(self.engine, def.comment),
        }

        Ok(())
    }

    /// Adds `constraint` to the table `at`. A check's columns aren't known.
    fn push_constraint(&mut self, by: &M, at: usize, constraint: &Constraint) {
        let columns = match constraint {
            Constraint::Unique(unique) => {
                unique.columns.iter().map(|c| c.name.to_owned()).collect()
            }
            Constraint::Check(_) => Vec::new(),
        };
        let named = Named {
            made: self.made(by),
            name: constraint.name().to_owned(),
        };

        self.tables[at].constraints.push(ConstraintState {
            named,
            kind: constraint.kind(),
            columns,
        });
    }

    /// Index `name` of the table `at`.
    fn index_object(&self, at: usize, name: &str) -> SchemaObject {
        SchemaObject::Index {
            table: self.tables[at].name.clone(),
            name: name.to_owned(),
        }
    }

    /// Constraint `name` of the table `at`.
    fn constraint_object(&self, at: usize, name: &str) -> SchemaObject {
        SchemaObject::Constraint {
            table: self.tables[at].name.clone(),
            name: name.to_owned(),
        }
    }
}
