//! `ALTER TABLE` as MySQL runs it, which changes the whole table at once.

use crate::ObjectKind;
use crate::fold::names::Name;
use crate::fold::parts::TableState;
use crate::fold::sql::change::NewName;
use crate::fold::sql::named::Missing;
use crate::fold::sql::objects::Kind;
use crate::fold::sql::whole::TableChange;
use crate::fold::{Context, FoldErrorKind};

/// The types of text that another character set may turn into a longer one.
const GROWING: [&str; 3] = ["tinytext", "text", "mediumtext"];

impl<M: Clone> Context<M> {
    pub(super) fn sql_change_table(
        &mut self,
        by: &M,
        change: &TableChange,
    ) -> Result<(), FoldErrorKind<M>> {
        let written = change.name.table();

        if self.is_aside(written) {
            return match &change.to {
                Some(to) => self.rename_relation(
                    by,
                    written,
                    Kind::Object(ObjectKind::View),
                    &NewName::Name(to.name.clone()),
                    Missing::Refuse,
                ),
                None => Ok(()),
            };
        }

        let table = self.canonical(written);

        match self.table(table)? {
            Some(at) => self.change_table(by, at, table, change)?,
            None => {
                self.sql_referenced(&change.keys, None)?;
                self.sql_change_strays(by, table, &change.columns)?;
            }
        }

        match &change.to {
            Some(to) if *to != change.name => {
                self.rename_table(by, table, self.canonical(to.table()))
            }
            _ => Ok(()),
        }
    }

    /// Makes `change` to the table `at`, which is named `table`, but for its
    /// name.
    fn change_table(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        change: &TableChange,
    ) -> Result<(), FoldErrorKind<M>> {
        let highest = self.highest(at);

        for dropped in &change.drops {
            self.mysql_drop_key(by, at, table, dropped)?;
        }

        self.sql_change_columns(by, at, table, &change.columns)?;

        if change.converts && grows(&self.tables[at]) {
            self.unreadable()?;
        }

        self.sql_referenced(&change.keys, None)?;
        self.mysql_rename_indexes(by, at, &change.renames)?;
        self.mysql_keys(by, at, &change.keys, highest)?;

        if let Some(comment) = &change.comment {
            self.tables[at].comment.clone_from(comment);
        }

        Ok(())
    }
}

/// Whether a column of `table` may get a longer type with another character
/// set.
fn grows<M>(table: &TableState<M>) -> bool {
    table
        .columns
        .iter()
        .any(|own| GROWING.contains(&own.column.declared.as_str()))
}
