//! Tables that SQL creates, alters and drops.

use super::columns::apply_edit;
use super::reach::sequence_beside;
use crate::fold::names::{Name, Space};
use crate::fold::parts::{KeyKind, Made, TableState};
use crate::fold::sql::change::{
    AlterTable, ColumnEdit, Drop, NewColumn, NewKey, NewName, NewTable, TableEdit,
};
use crate::fold::sql::named::Missing;
use crate::fold::sql::objects::{Kind, Target};
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{ObjectKind, Supplied};

/// The first epoch of what is only added if it isn't there: later than any a
/// step is in.
const TENTATIVE: u32 = u32::MAX / 2;

impl<M: Clone> Context<M> {
    pub(super) fn sql_table(&mut self, by: &M, table: &NewTable) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(table.name.table());

        self.sql_make_table(name, table.if_not_exists, |context| {
            context.sql_new_table(by, name, table)
        })
    }

    /// Makes the table `name` with `make`, unless there is one and the
    /// statement passes over it.
    pub(super) fn sql_make_table(
        &mut self,
        name: Name<'_>,
        if_not_exists: bool,
        make: impl FnOnce(&mut Self) -> Result<(), FoldErrorKind<M>>,
    ) -> Result<(), FoldErrorKind<M>> {
        let existing = self.find_table(name);

        self.touch(name);

        if if_not_exists {
            if existing.is_some() || self.is_passed_over(name, name.name)? {
                return Ok(());
            }

            if self.mode == Mode::Check {
                self.sql_table_if_missing(name, make);

                return Ok(());
            }
        }

        self.fresh(
            existing.map(|at| &self.tables[at].made),
            Scope::Database,
            name,
        )?;

        make(self)
    }

    /// Makes the table `name` when checking, unless it was there. Nothing
    /// about it is certain, and what would refuse it is ignored: the database
    /// skips the statement if there is such a table.
    fn sql_table_if_missing(
        &mut self,
        name: Name<'_>,
        make: impl FnOnce(&mut Self) -> Result<(), FoldErrorKind<M>>,
    ) {
        let _ = make(self);

        match self.find_table(name) {
            Some(at) => self.tables[at].doubt(),
            None => self.may_be_made(name),
        }
    }

    fn sql_new_table(
        &mut self,
        by: &M,
        name: Name<'_>,
        table: &NewTable,
    ) -> Result<(), FoldErrorKind<M>> {
        self.sql_referenced(&table.keys, Some(name))?;

        let columns = table
            .columns
            .iter()
            .map(|column| self.sql_column(by, column))
            .collect::<Result<Vec<_>, _>>()?;

        self.put_table(by, name, columns, table.comment.clone(), table.docs.clone());

        self.sql_keys(by, self.tables.len() - 1, &table.keys)
    }

    pub(super) fn sql_drop_tables(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut gone = Vec::new();

        for name in &dropped.names {
            if self.drop_temporary(by, name.table()) {
                continue;
            }

            let name = self.canonical(name.table());

            if dropped.if_exists && self.find_table(name).is_none() {
                self.touch(name);

                if self.mode == Mode::Check && dropped.drops == Drops::Cascade {
                    gone.push(Target::Relation(name.into()));
                }
            } else {
                if dropped.drops == Drops::Cascade {
                    let table = self.find_table(name).map(|at| &self.tables[at]);
                    let owned = table.into_iter().flat_map(TableState::sequences);

                    gone.extend(owned.map(|own| sequence_beside(name, own.to_owned())));
                    gone.push(Target::Relation(name.into()));
                }

                self.drop_table(by, name)?;
            }
        }

        match dropped.drops {
            Drops::Cascade => self.take_along(by, gone),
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
                    self.rename_relation(
                        by,
                        altered.name.table(),
                        Kind::Object(ObjectKind::View),
                        to,
                        Missing::of(altered.if_exists),
                    )?;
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
                    self.unknown_edited(by, name, edit)?;
                }

                return Ok(());
            }
        }

        if altered.edits.is_empty() {
            return self.table(name).map(drop);
        }

        let skips = self.may_skip(Missing::of(altered.if_exists), name);

        for edit in &altered.edits {
            let edited = self.sql_edit(by, name, edit);

            if edited.is_err() && skips {
                return Ok(());
            }

            edited?;
        }

        Ok(())
    }

    fn sql_new_column(
        &mut self,
        by: &M,
        at: usize,
        column: &NewColumn,
        keys: &[NewKey],
    ) -> Result<(), FoldErrorKind<M>> {
        self.sql_referenced(keys, None)?;
        self.put_column(at, self.sql_column(by, column)?)?;

        self.sql_keys(by, at, keys)
    }

    /// Adds a column to the table `at` when checking, unless it was there.
    /// Nothing it adds is certain, and what would refuse it is ignored: the
    /// database skips the clause if there is such a column. What the keys
    /// reference is looked at first, so that an unknown name is noted.
    fn sql_column_if_missing(&mut self, by: &M, at: usize, column: &NewColumn, keys: &[NewKey]) {
        let _ = self.sql_referenced(keys, None);
        let epoch = std::mem::replace(&mut self.epoch, TENTATIVE);
        let _ = self.sql_new_column(by, at, column, keys);

        self.epoch = epoch + (self.epoch - TENTATIVE);
        self.tables[at]
            .marks_mut()
            .filter(|made| made.since >= TENTATIVE)
            .for_each(Made::doubt);

        if self.find_column(at, &column.name).is_none() {
            self.bury(Scope::Table(at), Self::column_name(&column.name), None);
        }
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
            return self.unknown_edited(by, table, edit);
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

                if *if_not_exists && self.mode == Mode::Check {
                    self.sql_column_if_missing(by, at, column, keys);

                    return Ok(());
                }

                self.sql_new_column(by, at, column, keys)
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
            } => {
                let if_exists = Missing::of(*if_exists);

                self.sql_drop_constraint(by, at, table, name, if_exists, *drops)
            }
            TableEdit::RenameConstraint { from, to } => self.rename_constraint(by, at, from, to),
            TableEdit::AddKeys(keys) => {
                self.sql_referenced(keys, None)?;

                self.sql_keys(by, at, keys)
            }
            TableEdit::Rename(_) | TableEdit::RenameColumn { .. } => Ok(()),
        }
    }
}
