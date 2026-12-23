//! The columns of an enum in a table that SQL makes again. SQLite can't change
//! most of a table, so a migration makes another one with what is to change,
//! copies the rows, and gives it the name of the first. A column of SQLite
//! only says that it is text. So one that takes the place of a column of an
//! enum within a migration is taken for one of it too, though not for certain:
//! a change of the enum has to reach its rows.

use super::names::{Name, Space};
use super::parts::Origin;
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

        let columns = match self.find_table(table) {
            Some(at) => Some(&self.tables[at].columns),
            None => self
                .strays
                .iter()
                .find(|own| own.is(self.engine, table))
                .map(|own| &own.columns),
        };
        let columns: Vec<_> = columns
            .into_iter()
            .flatten()
            .filter(|column| column.uses.is_some())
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
        if !self.remakes() {
            return;
        }

        let engine = self.engine;
        let table = &mut self.tables[at];
        let kept: Vec<_> = self
            .remade
            .iter()
            .rev()
            .filter(|own| own.is(engine, table.name()))
            .flat_map(|own| &own.columns)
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
                column.former.clone_from(&before.former);
                column.made.doubt();
            }
        }
    }

    /// Whether tables are made again to change them. A schema that is built
    /// takes nothing for an enum that doesn't say so.
    fn remakes(&self) -> bool {
        self.engine == Engine::Sqlite && self.mode == Mode::Check
    }
}
