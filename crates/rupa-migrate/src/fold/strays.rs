//! The columns of an enum that steps added to tables no step made, such as
//! one a SQL step created. The check knows nothing else of those tables, but
//! a change of the enum has to reach the columns on MySQL and SQLite, and
//! generating a schema has to know the enum of every set column.

use rupa_core::schema::ColumnDef;

use super::names::{Name, Qualified, Space};
use super::parts::{ColumnState, Form, Origin};
use super::{Context, FoldErrorKind, spell};
use crate::{DatabaseColumnType, Engine};

/// A table no step made, and the columns of an enum that steps added to it.
#[derive(Debug, Clone)]
pub(super) struct Stray<M> {
    pub(super) table: Qualified,
    pub(super) columns: Vec<ColumnState<M>>,
}

impl<M> Stray<M> {
    /// Whether the table is `table` on `engine`.
    pub(super) fn is(&self, engine: Engine, table: Name<'_>) -> bool {
        self.table.table().is(engine, table)
    }
}

impl<M: Clone> Context<M> {
    /// Keeps the column `def` of `table`, which no step made, if it is of a
    /// type with a name, in place of what was known of it. PostgreSQL needs
    /// only its set columns kept, which don't say of which enum they are: any
    /// other follows its type itself.
    pub(super) fn stray_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let set = matches!(spell::named(def.ty), Some((Form::Set, _)));

        if self.engine == Engine::Postgres && !set {
            self.hear_column(def);

            return Ok(());
        }

        let state = self.column_state(by, def)?;

        self.put_stray(table, state);

        Ok(())
    }

    /// Keeps the column `state` of `table`, which no step made, if an enum may
    /// be its type.
    pub(super) fn put_stray(&mut self, table: Name<'_>, state: ColumnState<M>) {
        let engine = self.engine;
        let listed = state.origin == Origin::Sql
            && matches!(
                state.column.ty,
                DatabaseColumnType::Enum(_) | DatabaseColumnType::Set(_)
            );

        self.drop_stray_column(table, &state.column.name);

        if state.uses.is_none() && !listed {
            return;
        }

        match self.strays.iter_mut().find(|own| own.is(engine, table)) {
            Some(own) => own.columns.push(state),
            None => self.strays.push(Stray {
                table: table.into(),
                columns: vec![state],
            }),
        }

        self.keep_bits(table);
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

    pub(super) fn drop_stray_column(&mut self, table: Name<'_>, column: &str) {
        let engine = self.engine;

        if let Some(columns) = self.stray_columns(table) {
            columns.retain(|own| !named(engine, own, column));
        }
    }

    pub(super) fn rename_stray_column(&mut self, table: Name<'_>, from: &str, to: &str) {
        let engine = self.engine;

        if let Some(own) = self
            .stray_columns(table)
            .and_then(|columns| columns.iter_mut().find(|own| named(engine, own, from)))
        {
            own.rename(to);
        }
    }

    pub(super) fn rename_strays(&mut self, table: Name<'_>, to: Name<'_>) {
        let engine = self.engine;

        self.forget_strays(to);

        for own in self.strays.iter_mut().filter(|own| own.is(engine, table)) {
            own.table = to.into();
        }
    }

    /// Forgets the columns of `table`, which is gone or which a step made.
    pub(super) fn forget_strays(&mut self, table: Name<'_>) {
        let engine = self.engine;

        self.strays.retain(|own| !own.is(engine, table));
    }

    pub(super) fn stray_columns(&mut self, table: Name<'_>) -> Option<&mut Vec<ColumnState<M>>> {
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
