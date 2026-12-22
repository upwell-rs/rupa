//! Tables that SQL creates, alters and drops.

use super::columns::apply_edit;
use crate::Supplied;
use crate::fold::names::{Name, Space};
use crate::fold::parts::{KeyKind, Made};
use crate::fold::sql::change::{AlterTable, ColumnEdit, Drop, NewName, NewTable, TableEdit};
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};

/// The first epoch of what is only added if it isn't there: later than any a
/// step is in.
const TENTATIVE: u32 = u32::MAX / 2;

impl<M: Clone> Context<M> {
    pub(super) fn sql_table(&mut self, by: &M, table: &NewTable) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(table.name.table());
        let existing = self.find_table(name);

        self.touch(name);

        if table.if_not_exists && existing.is_some() {
            return Ok(());
        }

        if table.if_not_exists && self.is_beside(name) {
            return self.unreadable();
        }

        self.fresh(
            existing.map(|at| &self.tables[at].made),
            Scope::Database,
            name,
        )?;

        self.sql_referenced(&table.keys, Some(name))?;

        let columns = table
            .columns
            .iter()
            .map(|column| self.sql_column(by, column))
            .collect::<Result<Vec<_>, _>>()?;

        self.put_table(by, name, columns, None, table.docs.clone());
        self.sql_keys(by, self.tables.len() - 1, &table.keys)?;

        if table.if_not_exists && self.mode == Mode::Check {
            self.tables
                .last_mut()
                .expect("the table was just added")
                .doubt();
        }

        Ok(())
    }

    pub(super) fn sql_drop_tables(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut sequences = Vec::new();

        for name in &dropped.names {
            if self.drop_temporary(name.table()) {
                continue;
            }

            let name = self.canonical(name.table());

            if dropped.if_exists && self.find_table(name).is_none() {
                self.touch(name);
            } else {
                if let Some(at) = self.find_table(name) {
                    sequences.extend(self.tables[at].sequences().map(str::to_owned));
                }

                self.drop_table(by, name)?;
            }
        }

        match dropped.drops {
            Drops::Cascade => self.reached(&sequences),
            Drops::Alone => Ok(()),
        }
    }

    pub(super) fn sql_alter_table(
        &mut self,
        by: &M,
        altered: &AlterTable,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(altered.name.table());

        if self.is_aside(altered.name.table()) {
            for edit in &altered.edits {
                if let TableEdit::Rename(to) = edit {
                    self.rename_aside(altered.name.table(), to);
                }
            }

            return Ok(());
        }

        if self.find_table(name).is_none() {
            let index = Name {
                space: Space::Index,
                ..name
            };

            if let [TableEdit::Rename(NewName::Name(to))] = altered.edits.as_slice()
                && self.is_index(index)
            {
                return self.rename_index(by, index, to);
            }

            if altered.if_exists {
                self.touch(name);

                for edit in &altered.edits {
                    if let TableEdit::Rename(to) = edit {
                        self.may_be_made(self.renamed(name, to));
                    }
                }

                return Ok(());
            }
        }

        if altered.edits.is_empty() {
            return self.table(name).map(drop);
        }

        for edit in &altered.edits {
            self.sql_edit(by, name, edit)?;
        }

        Ok(())
    }

    /// Runs `add`, which adds to the table `at` what may have been there: it
    /// refuses nothing that is, and nothing it adds is certain.
    fn tentatively(
        &mut self,
        at: usize,
        add: impl FnOnce(&mut Self) -> Result<(), FoldErrorKind<M>>,
    ) -> Result<(), FoldErrorKind<M>> {
        let epoch = std::mem::replace(&mut self.epoch, TENTATIVE);
        let added = add(self);

        self.epoch = epoch + (self.epoch - TENTATIVE);
        self.tables[at]
            .marks_mut()
            .filter(|made| made.since >= TENTATIVE)
            .for_each(Made::doubt);

        added
    }

    /// Takes `name` as one that a statement `IF EXISTS` may have given
    /// something no step made. When building a schema there is no such thing.
    pub(super) fn may_be_made(&mut self, name: Name<'_>) {
        if self.mode == Mode::Check {
            self.bury(Scope::Database, name, None);
        }
    }

    fn sql_edit(
        &mut self,
        by: &M,
        table: Name<'_>,
        edit: &TableEdit,
    ) -> Result<(), FoldErrorKind<M>> {
        match edit {
            TableEdit::Rename(to) => return self.rename_table(by, table, self.renamed(table, to)),
            TableEdit::RenameColumn { from, to } => return self.rename_column(by, table, from, to),
            _ => {}
        }

        let Some(at) = self.table(table)? else {
            return Ok(());
        };

        match edit {
            TableEdit::AddColumn {
                column,
                keys,
                if_not_exists,
            } => {
                if *if_not_exists && self.find_column(at, &column.name).is_some() {
                    return Ok(());
                }

                self.sql_referenced(keys, None)?;

                let add = |context: &mut Self| {
                    context.put_column(at, context.sql_column(by, column)?)?;

                    context.sql_keys(by, at, keys)
                };

                if *if_not_exists && self.mode == Mode::Check {
                    self.tentatively(at, add)
                } else {
                    add(self)
                }
            }
            TableEdit::DropColumn {
                name,
                if_exists,
                drops,
            } => {
                if *if_exists && self.find_column(at, name).is_none() {
                    return Ok(());
                }

                self.sql_drop_column(by, at, table, name, *drops)
            }
            TableEdit::AlterColumn { name, edit } => {
                if let Some(column) = self.column(at, name)? {
                    let retyped = self.retyped(edit)?;
                    let state = &mut self.tables[at].columns[column];
                    let identity = |supplied| supplied == Some(Supplied::Identity);
                    let was = identity(state.column.supplied);

                    apply_edit(state, edit, retyped);

                    let is = identity(state.column.supplied);

                    if was && !is {
                        state.sequences.pop();
                    } else if is && !was {
                        self.own_sequence(at, column);
                    }

                    if *edit == ColumnEdit::Nullable(true) {
                        self.tables[at].constraints.retain(|own| {
                            own.kind != KeyKind::NotNull || !own.columns.contains(name)
                        });
                    }
                }

                Ok(())
            }
            TableEdit::DropConstraint {
                name,
                if_exists,
                drops,
            } => self.sql_drop_constraint(by, at, table, name, *if_exists, *drops),
            TableEdit::RenameConstraint { from, to } => self.rename_constraint(by, at, from, to),
            TableEdit::AddKeys(keys) => {
                self.sql_referenced(keys, None)?;

                self.sql_keys(by, at, keys)
            }
            TableEdit::Rename(_) | TableEdit::RenameColumn { .. } => Ok(()),
        }
    }
}
