//! The columns of an enum that steps added to tables no step made, such as
//! one a SQL step created. The check knows nothing else of those tables, but
//! a change of the enum has to reach the columns on MySQL and SQLite.

use rupa_core::ir::TableRef;
use rupa_core::schema::ColumnDef;

use super::names::{Name, Space};
use super::parts::ColumnState;
use super::{Context, FoldErrorKind};
use crate::Engine;

/// A table no step made, and the columns of an enum that steps added to it.
#[derive(Debug, Clone)]
pub(super) struct Stray<M> {
    pub(super) table: TableRef,
    pub(super) columns: Vec<ColumnState<M>>,
}

impl<M> Stray<M> {
    /// Whether the table is `table` on `engine`.
    fn is(&self, engine: Engine, table: TableRef) -> bool {
        Name::from(self.table).is(engine, table.into())
    }
}

impl<M: Clone> Context<M> {
    /// Keeps the column `def` of `table`, which no step made, if it is of a
    /// type with a name, in place of what was known of it. PostgreSQL needs
    /// none kept: its columns follow the type themselves.
    pub(super) fn stray_column(
        &mut self,
        by: &M,
        table: TableRef,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;

        if engine == Engine::Postgres {
            return Ok(());
        }

        let state = self.column_state(by, def)?;

        self.drop_stray_column(table, def.name);

        if state.uses.is_none() {
            return Ok(());
        }

        match self.strays.iter_mut().find(|own| own.is(engine, table)) {
            Some(own) => own.columns.push(state),
            None => self.strays.push(Stray {
                table,
                columns: vec![state],
            }),
        }

        Ok(())
    }

    /// Keeps the column `def` of the table `at`, which a step restates with
    /// its comment on MySQL though no step made it, if it is of a type with
    /// a name. Its enum is then known, and nothing else is certain of it.
    pub(super) fn known_column(
        &mut self,
        by: &M,
        at: usize,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        if self.engine != Engine::MySql {
            return Ok(());
        }

        let mut state = self.column_state(by, def)?;

        if state.uses.is_some() {
            state.made.doubt();
            self.tables[at].columns.push(state);
        }

        Ok(())
    }

    pub(super) fn drop_stray_column(&mut self, table: TableRef, column: &str) {
        let engine = self.engine;

        if let Some(columns) = self.stray_columns(table) {
            columns.retain(|own| !named(engine, own, column));
        }
    }

    pub(super) fn rename_stray_column(&mut self, table: TableRef, from: &str, to: &'static str) {
        let engine = self.engine;

        if let Some(own) = self
            .stray_columns(table)
            .and_then(|columns| columns.iter_mut().find(|own| named(engine, own, from)))
        {
            own.rename(to);
        }
    }

    pub(super) fn rename_strays(&mut self, table: TableRef, to: &'static str) {
        let engine = self.engine;

        self.forget_strays(TableRef { name: to, ..table });

        for own in self.strays.iter_mut().filter(|own| own.is(engine, table)) {
            own.table.name = to;
        }
    }

    /// Forgets the columns of `table`, which is gone or which a step made.
    pub(super) fn forget_strays(&mut self, table: TableRef) {
        let engine = self.engine;

        self.strays.retain(|own| !own.is(engine, table));
    }

    fn stray_columns(&mut self, table: TableRef) -> Option<&mut Vec<ColumnState<M>>> {
        let engine = self.engine;

        self.strays
            .iter_mut()
            .find(|own| own.is(engine, table))
            .map(|own| &mut own.columns)
    }
}

/// Whether `state` is the column `name` on `engine`.
fn named<M>(engine: Engine, state: &ColumnState<M>, name: &str) -> bool {
    super::names::same(engine, Space::Column, &state.column.name, name)
}
