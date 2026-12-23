//! The columns of an enum in a table that SQL makes again. SQLite can't change
//! most of a table, so a migration makes another one with what is to change,
//! copies the rows, and gives it the name of the first. A column of SQLite
//! only says that it is text. So one that takes the place of a column of an
//! enum within a migration is taken for one of it too, though not for certain:
//! a change of the enum has to reach its rows.
//!
//! No one knows which rows SQL copies. So where a migration runs any, sets that
//! take the place of others it dropped keep the bits of those too.

use super::enum_bits::Life;
use super::label_bit::Kept;
use super::names::{Name, Qualified, Space};
use super::parts::{ColumnState, Form, Origin, TypeUse};
use super::strays::Stray;
use super::{Context, Mode, names};
use crate::Engine;

impl<M: Clone> Context<M> {
    /// Keeps the columns of an enum of `table` as they are, before something
    /// of it is dropped or renamed.
    pub(super) fn keep_enums(&mut self, table: Name<'_>) {
        if !self.remakes() {
            return;
        }

        let columns: Vec<_> = self
            .columns_of_table(table)
            .into_iter()
            .flatten()
            .map(|column| &*column)
            .filter(|column| column.uses.is_some() || column.bits.is_some())
            .cloned()
            .collect();

        if !columns.is_empty() {
            self.remade.push(Stray {
                table: table.into(),
                columns,
            });
        }
    }

    /// Takes the columns of the table `at` that SQL made for one of an enum
    /// where the table of its name had such a column.
    pub(super) fn take_enums(&mut self, at: usize) {
        if self.engine == Engine::Sqlite && self.mode == Mode::Check {
            self.take_columns(at);
        }

        let table = Qualified::from(self.tables[at].name());

        self.keep_bits(table.table());
    }

    /// Takes the columns SQL made in place of one of an enum for one of it. A
    /// schema that is built takes nothing for an enum that doesn't say so.
    fn take_columns(&mut self, at: usize) {
        let engine = self.engine;
        let is_there = |used: &TypeUse| {
            let own = self.bits.iter().find(|own| own.is(engine, used.name()));

            own.is_none_or(|own| own.life != Life::Dropped)
        };
        let table = &mut self.tables[at];
        let kept: Vec<_> = self
            .remade
            .iter()
            .rev()
            .filter(|own| own.is(engine, table.name()))
            .flat_map(|own| &own.columns)
            .filter(|own| own.uses.as_ref().is_some_and(is_there))
            .collect();

        for column in &mut table.columns {
            if column.origin != Origin::Sql || column.uses.is_some() {
                continue;
            }

            let before = kept.iter().find(|own| {
                names::same(engine, Space::Column, &own.column.name, &column.column.name)
            });

            if let Some(before) = before {
                column.uses.clone_from(&before.uses);
                column.made.doubt();
            }
        }
    }

    /// Gives the sets of `table` the bits of those that this migration dropped
    /// from a column of the same name, or that were of an enum of the same name.
    pub(super) fn keep_bits(&mut self, table: Name<'_>) {
        let Some(mut columns) = self.columns_of_table(table).map(std::mem::take) else {
            return;
        };

        for state in &mut columns {
            let kept = self.dropped_for(table, state);

            match (&mut state.uses, &mut state.bits) {
                (Some(used), _) => used.kept.extend(kept),
                (None, Some(bits)) => {
                    let own = bits.clone();

                    bits.join(&kept, own.labels.iter().map(|own| own.label.as_str()));
                }
                (None, None) => {}
            }
        }

        if let Some(own) = self.columns_of_table(table) {
            *own = columns;
        }
    }

    /// The bits of the dropped sets that `state`, a column of `table`, takes the
    /// place of.
    fn dropped_for(&self, table: Name<'_>, state: &ColumnState<M>) -> Kept {
        let engine = self.engine;
        let used = state.uses.as_ref().filter(|used| used.form == Form::Set);
        let mut kept = Kept::default();

        for own in &self.remade {
            for before in &own.columns {
                let name = &before.column.name;
                let of_column = own.is(engine, table)
                    && names::same(engine, Space::Column, name, &state.column.name);
                let of_enum = used
                    .zip(before.uses.as_ref())
                    .is_some_and(|(used, own)| own.is_set_of(engine, used.name()));

                if of_column || of_enum {
                    kept.extend(self.kept_by(before, used).unwrap_or_default());
                }
            }
        }

        kept
    }

    /// The sets of the enum `name`, live and dropped, which let go of it when it
    /// is dropped where there are no types of one's own.
    pub(super) fn sets_let_go(&mut self, name: Name<'_>) -> Vec<Stray<M>> {
        let engine = self.engine;
        let tables: Vec<Qualified> = self
            .holders()
            .filter(|_| engine == Engine::Sqlite)
            .map(|(schema, table, _)| Name::table(schema, table).into())
            .collect();

        for table in &tables {
            self.keep_enums(table.table());
        }

        let mut sets = self.remade.clone();

        for own in &mut sets {
            own.columns.retain(|column| {
                let used = column.uses.as_ref();

                used.is_some_and(|used| used.is_set_of(engine, name))
            });
        }

        sets
    }

    /// The columns of `table`, whether or not a step made it.
    fn columns_of_table(&mut self, table: Name<'_>) -> Option<&mut Vec<ColumnState<M>>> {
        match self.find_table(table) {
            Some(at) => Some(&mut self.tables[at].columns),
            None => self.stray_columns(table),
        }
    }

    /// Whether SQL of this migration may make tables again to change them, and
    /// copy sets by their bits.
    fn remakes(&self) -> bool {
        self.mixed && self.engine != Engine::MySql
    }
}
