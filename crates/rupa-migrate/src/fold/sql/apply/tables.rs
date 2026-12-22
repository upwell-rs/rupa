//! Tables that SQL creates, alters and drops.

use super::columns::apply_edit;
use crate::Engine;
use crate::fold::generated::borrowed;
use crate::fold::names::{Name, Space};
use crate::fold::parts::{ColumnState, KeyKind, Value};
use crate::fold::sql::change::{
    AlterTable, ColumnEdit, Drop, NOT_NULL, NewColumn, NewName, NewTable, Rule, TableEdit,
};
use crate::fold::state::Scope;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    pub(super) fn sql_table(&mut self, by: &M, table: &NewTable) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(table.name.table());
        let existing = self.find_table(name);

        self.touch(name);

        if table.if_not_exists && existing.is_some() {
            return Ok(());
        }

        self.fresh(
            existing.map(|at| &self.tables[at].made),
            Scope::Database,
            name,
        )?;

        for key in &table.keys {
            if let Rule::Foreign(references) = &key.rule
                && references.table != table.name
            {
                self.sql_referenced(references)?;
            }
        }

        let columns = table
            .columns
            .iter()
            .map(|column| self.table_column(by, name, column))
            .collect::<Result<Vec<_>, _>>()?;

        self.reader.asides.forget(self.engine, name);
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

    /// The column `new` of `table`. The default of a `serial` names its
    /// sequence.
    fn table_column(
        &self,
        by: &M,
        table: Name<'_>,
        new: &NewColumn,
    ) -> Result<ColumnState<M>, FoldErrorKind<M>> {
        let mut state = self.sql_column(by, new)?;

        if state.value == Value::Sequence {
            state.value = Value::Expression(format!("nextval('{}_{}_seq')", table.name, new.name));
        }

        Ok(state)
    }

    pub(super) fn sql_drop_tables(
        &mut self,
        by: &M,
        dropped: &Drop,
    ) -> Result<(), FoldErrorKind<M>> {
        for name in &dropped.names {
            let name = self.canonical(name.table());

            if self.reader.asides.drop_temporary(name) {
                continue;
            }

            if dropped.if_exists && self.find_table(name).is_none() {
                self.touch(name);
            } else {
                self.drop_table(by, name)?;
            }
        }

        Ok(())
    }

    pub(super) fn sql_alter_table(
        &mut self,
        by: &M,
        altered: &AlterTable,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(altered.name.table());

        if self.is_aside(name) {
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

                let mut state = self.table_column(by, table, column)?;

                if *if_not_exists && self.mode == Mode::Check {
                    state.made.doubt();
                }

                self.put_column(at, state)?;

                self.sql_keys(by, at, keys)
            }
            TableEdit::DropColumn {
                name,
                if_exists,
                drops: _,
            } => {
                if *if_exists && self.find_column(at, name).is_none() {
                    return Ok(());
                }

                self.sql_drop_column(by, at, table, name)
            }
            TableEdit::AlterColumn { name, edit } => {
                if let Some(column) = self.column(at, name)? {
                    let retyped = self.retyped(edit)?;

                    apply_edit(&mut self.tables[at].columns[column], edit, retyped);

                    if *edit == ColumnEdit::Nullable(true) {
                        self.tables[at].constraints.retain(|own| {
                            own.kind != KeyKind::NotNull || !own.columns.contains(name)
                        });
                    }
                }

                Ok(())
            }
            TableEdit::AddKey(key) => {
                if let Rule::Foreign(references) = &key.rule {
                    self.sql_referenced(references)?;
                }

                self.sql_keys(by, at, std::slice::from_ref(key))
            }
            TableEdit::DropConstraint {
                name,
                if_exists,
                drops,
            } => self.sql_drop_constraint(by, at, table, name, *if_exists, *drops),
            TableEdit::RenameConstraint { from, to } => self.rename_constraint(by, at, from, to),
            TableEdit::Rename(_) | TableEdit::RenameColumn { .. } => Ok(()),
        }
    }

    /// Drops the column `name` and on PostgreSQL those computed from it. The
    /// text of an expression only shows which words can be columns, so how
    /// those went isn't certain.
    fn sql_drop_column(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let computed = if self.engine == Engine::Postgres {
            self.computed_from(at, name)
        } else {
            Vec::new()
        };

        self.drop_column(by, table, name)?;

        for column in computed {
            self.drop_column(by, table, &column)?;

            if self.mode == Mode::Check {
                self.bury(Scope::Table(at), Self::column_name(&column), None);
            }
        }

        Ok(())
    }

    fn sql_drop_constraint(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        name: &str,
        if_exists: bool,
        drops: Drops,
    ) -> Result<(), FoldErrorKind<M>> {
        let known = self.has_constraint(at, name);
        let state = &self.tables[at];
        let key = state
            .constraints
            .iter()
            .find(|own| own.is(self.engine, name));

        if !known && name.contains(NOT_NULL) {
            return self.unreadable();
        }

        if !known && if_exists {
            return Ok(());
        }

        let columns = key
            .filter(|key| drops == Drops::Cascade && key.kind.is_indexed())
            .filter(|key| {
                let columns = sorted(&key.columns);
                let same = state
                    .constraints
                    .iter()
                    .filter(|own| own.kind.is_indexed() && sorted(&own.columns) == columns);

                same.count() == 1
            })
            .map(|key| key.columns.clone());

        let required = key
            .filter(|key| key.kind == KeyKind::NotNull)
            .map(|key| key.columns.clone())
            .unwrap_or_default();

        self.drop_constraint(by, table, name, KeyKind::Check)?;

        for name in required {
            if let Some(column) = self.find_column(at, &name) {
                self.tables[at].columns[column].column.nullable = true;
            }
        }

        if let Some(columns) = columns {
            let columns = sorted(&columns);

            self.drop_references(table, |own| sorted(own) == columns);
        }

        Ok(())
    }
}

/// `names` in an order of their own, to compare two lists regardless of
/// theirs.
fn sorted(names: &[String]) -> Vec<&str> {
    let mut names = borrowed(names);

    names.sort_unstable();

    names
}
