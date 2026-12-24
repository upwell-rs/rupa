//! The columns one statement of MySQL changes, whose clauses call them what
//! they were called before it.

use std::borrow::Cow;

use super::columns::apply_edit;
use crate::fold::names::{self, Name, Space};
use crate::fold::parts::{ColumnState, Origin};
use crate::fold::sql::change::ColumnEdit;
use crate::fold::sql::whole::{ColumnChange, ColumnPlace};
use crate::fold::{Context, FoldErrorKind};
use crate::{DatabaseColumn, DatabaseColumnType, DatabaseIndexPart};

/// A name no column or index can have, for one that waits for its own.
const WAITING: &str = "\0";

/// The types of text and bytes of which an index can only hold a prefix.
const LONG: [&str; 8] = [
    "tinytext",
    "text",
    "mediumtext",
    "longtext",
    "tinyblob",
    "blob",
    "mediumblob",
    "longblob",
];

impl<M: Clone> Context<M> {
    /// Makes `changes` to the columns of the table `at`, which is named
    /// `table`.
    pub(super) fn sql_change_columns(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        changes: &[ColumnChange],
    ) -> Result<(), FoldErrorKind<M>> {
        if changes
            .iter()
            .any(|change| self.takes_over(at, changes, change))
        {
            self.unreadable()?;
        }

        for change in changes {
            match change {
                ColumnChange::Edit { name, edit } => self.sql_edit_column(at, name, edit)?,
                ColumnChange::Drop(name) => self.drop_column(by, table, name)?,
                _ => {}
            }
        }

        let Some(renames) = in_order(renames(changes), |a, b| self.same(Space::Column, a, b))
        else {
            return self.unreadable();
        };

        for (from, to) in renames {
            self.rename_column(by, table, &from, &to)?;
        }

        for change in changes {
            match change {
                ColumnChange::Restate { column, .. } => {
                    let state = self.sql_column(by, column)?;

                    self.restate(at, state)?;
                }
                ColumnChange::Add { column, .. } => {
                    self.put_column(at, self.sql_column(by, column)?)?;
                }
                _ => {}
            }
        }

        self.place(at, changes)?;
        self.shorten(at);

        Ok(())
    }

    /// Whether `change` adds a column to the table `at` under the name of one
    /// in a key, which goes for it by another of `changes`: MySQL keeps the
    /// new one in the key, as a prefix or not.
    fn takes_over(&self, at: usize, changes: &[ColumnChange], change: &ColumnChange) -> bool {
        let ColumnChange::Add { column, .. } = change else {
            return false;
        };
        let leaves = changes.iter().any(|other| match other {
            ColumnChange::Drop(from)
            | ColumnChange::Rename { from, .. }
            | ColumnChange::Restate { from, .. } => self.same(Space::Column, from, &column.name),
            _ => false,
        });
        let table = &self.tables[at];
        let keys = table
            .constraints
            .iter()
            .filter(|own| own.kind.is_indexed())
            .flat_map(|own| &own.columns);
        let parts = table
            .indexes
            .iter()
            .flat_map(|own| &own.index.parts)
            .filter_map(|part| match part {
                DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } => {
                    Some(column)
                }
                _ => None,
            });

        leaves
            && keys
                .chain(parts)
                .any(|own| self.same(Space::Column, own, &column.name))
    }

    fn sql_edit_column(
        &mut self,
        at: usize,
        name: &str,
        edit: &ColumnEdit,
    ) -> Result<(), FoldErrorKind<M>> {
        let retyped = self.retyped(edit)?;

        if let Some(column) = self.column(at, name)? {
            apply_edit(&mut self.tables[at].columns[column], edit, retyped);
        }

        Ok(())
    }

    /// Makes the column of the name of `state` in the table `at` be `state`.
    /// It keeps who made it and what the `--` lines said of it.
    fn restate(&mut self, at: usize, mut state: ColumnState<M>) -> Result<(), FoldErrorKind<M>> {
        let keyed = self.tables[at]
            .primary_key()
            .iter()
            .any(|key| self.same(Space::Column, key, &state.column.name));

        state.column.nullable &= !keyed;

        let Some(column) = self.column(at, &state.column.name)? else {
            state.made.doubt();
            self.tables[at].columns.push(state);

            return Ok(());
        };
        let own = &mut self.tables[at].columns[column];

        succeed(own, state);

        Ok(())
    }

    /// Changes the columns of `table`, which no step made, of which only those
    /// that may be of an enum are known.
    pub(super) fn sql_change_strays(
        &mut self,
        by: &M,
        table: Name<'_>,
        changes: &[ColumnChange],
    ) -> Result<(), FoldErrorKind<M>> {
        for change in changes {
            if let ColumnChange::Drop(name) = change {
                self.drop_stray_column(table, name);
                self.marks.drop_member(self.engine, table, name);
            }
        }

        let Some(renames) = in_order(renames(changes), |a, b| self.same(Space::Column, a, b))
        else {
            return self.unreadable();
        };

        for (from, to) in renames {
            self.rename_stray_column(table, &from, &to);
            self.marks.rename_member(self.engine, table, &from, &to);
        }

        for change in changes {
            let (ColumnChange::Restate { column, .. } | ColumnChange::Add { column, .. }) = change
            else {
                continue;
            };
            let engine = self.engine;
            let state = self.sql_column(by, column)?;
            let own = self.stray_columns(table).and_then(|columns| {
                let at = columns.iter().position(|own| {
                    names::same(engine, Space::Column, &own.column.name, &column.name)
                })?;

                Some(columns.remove(at))
            });
            let state = match own {
                Some(mut own) => {
                    succeed(&mut own, state);

                    own
                }
                None => state,
            };

            self.put_stray(table, state);
        }

        Ok(())
    }

    /// Moves the columns `changes` adds or gives a place to where they go.
    /// All of them leave first, so that each finds only those before it.
    fn place(&mut self, at: usize, changes: &[ColumnChange]) -> Result<(), FoldErrorKind<M>> {
        let mut moved = Vec::new();

        for change in changes {
            let (column, place) = match change {
                ColumnChange::Add { column, place } => (column, place.as_ref()),
                ColumnChange::Restate {
                    column,
                    place: Some(place),
                    ..
                } => (column, Some(place)),
                _ => continue,
            };

            if let Some(own) = self.find_column(at, &column.name) {
                moved.push((self.tables[at].columns.remove(own), place));
            }
        }

        for (state, place) in moved {
            let to = match place {
                Some(ColumnPlace::First) => Some(0),
                Some(ColumnPlace::After(column)) => self.column(at, column)?.map(|own| own + 1),
                None => None,
            };
            let columns = &mut self.tables[at].columns;

            columns.insert(to.unwrap_or(columns.len()), state);
        }

        Ok(())
    }

    /// Makes the parts of the indexes of the table `at` that hold a prefix
    /// hold the column where that is no longer than it.
    fn shorten(&mut self, at: usize) {
        let mut indexes = std::mem::take(&mut self.tables[at].indexes);

        for part in indexes.iter_mut().flat_map(|own| &mut own.index.parts) {
            if let DatabaseIndexPart::Prefix { column, length } = part
                && self.is_whole(at, column, *length)
            {
                *part = DatabaseIndexPart::Column(std::mem::take(column));
            }
        }

        self.tables[at].indexes = indexes;
    }

    /// `part` of an index of the table `at` as the server keeps it: the whole
    /// column where its prefix is as long as that, or it has none.
    pub(super) fn shortened(&self, at: usize, part: DatabaseIndexPart) -> DatabaseIndexPart {
        match part {
            DatabaseIndexPart::Prefix { column, length } if self.is_whole(at, &column, length) => {
                DatabaseIndexPart::Column(column)
            }
            part => part,
        }
    }

    /// Whether a prefix of `length` of the column `column` of the table `at`
    /// is the whole of it.
    fn is_whole(&self, at: usize, column: &str, length: u32) -> bool {
        self.find_column(at, column).is_some_and(|own| {
            let declared = &self.tables[at].columns[own].column.declared;

            match characters(declared) {
                Some(characters) => length >= characters,
                None => !LONG.contains(&declared.as_str()),
            }
        })
    }
}

/// Makes the column `own` what it is once SQL restates it as `new`. It keeps
/// who made it and its docs, and is still of its enum if it lists some of the
/// same labels in the same way, as after a label is added to it.
fn succeed<M>(own: &mut ColumnState<M>, new: ColumnState<M>) {
    match (&own.column.ty, &new.column.ty) {
        (DatabaseColumnType::Enum(before), DatabaseColumnType::Enum(after))
        | (DatabaseColumnType::Set(before), DatabaseColumnType::Set(after))
            if after.iter().any(|label| before.contains(label)) =>
        {
            if let Some(used) = &mut own.uses {
                used.labels.clone_from(after);
            }
        }
        _ => {
            own.origin = Origin::Sql;
            own.uses = None;
        }
    }

    let docs = own.column.docs.take();

    own.column = DatabaseColumn { docs, ..new.column };
    own.value = new.value;
    own.sequences = Vec::new();
    own.bits = None;
}

/// The names `changes` gives columns, each with the one before it. A column
/// that is restated is spelled as it is then, if only in another case.
fn renames(changes: &[ColumnChange]) -> Vec<(&str, &str)> {
    changes
        .iter()
        .filter_map(|change| match change {
            ColumnChange::Rename { from, to } => Some((from.as_str(), to.as_str())),
            ColumnChange::Restate { from, column, .. } => {
                Some((from.as_str(), column.name.as_str()))
            }
            _ => None,
        })
        .collect()
}

/// A name and the one it gives way to.
type Renamed<'n> = (Cow<'n, str>, Cow<'n, str>);

/// `renames`, which happen at once, in an order in which each new name is free
/// by the time it is given. Where they go round in a circle, one waits under
/// another name. There is none if one is renamed twice or two get the same
/// name, which the server refuses.
pub(super) fn in_order<'n>(
    mut left: Vec<(&'n str, &'n str)>,
    same: impl Fn(&str, &str) -> bool,
) -> Option<Vec<Renamed<'n>>> {
    let repeats = left.iter().enumerate().any(|(at, (from, to))| {
        left[..at]
            .iter()
            .any(|(other, target)| same(other, from) || same(target, to))
    });
    let mut order: Vec<Renamed<'n>> = Vec::with_capacity(left.len());
    let mut waiting = Vec::new();

    if repeats {
        return None;
    }

    while !left.is_empty() {
        let free = (0..left.len()).find(|&at| {
            left.iter()
                .enumerate()
                .all(|(other, (from, _))| other == at || !same(from, left[at].1))
        });

        if let Some(at) = free {
            let (from, to) = left.remove(at);

            order.push((from.into(), to.into()));
        } else {
            let (from, to) = left.remove(0);
            let aside = format!("{WAITING}{}", waiting.len());

            order.push((from.into(), aside.clone().into()));
            waiting.push((aside.into(), to.into()));
        }
    }

    order.append(&mut waiting);

    Some(order)
}

/// How many characters or bytes a column of the type `declared` holds, if that
/// says it.
fn characters(declared: &str) -> Option<u32> {
    let (kind, rest) = declared.split_once('(')?;

    matches!(kind, "char" | "varchar" | "binary" | "varbinary")
        .then(|| rest.strip_suffix(')')?.parse().ok())
        .flatten()
}
