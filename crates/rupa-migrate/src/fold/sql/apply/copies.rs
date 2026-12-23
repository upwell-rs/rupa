//! Tables that MySQL copies and renames.

use crate::ObjectKind;
use crate::fold::mysql::Numbered;
use crate::fold::names::Qualified;
use crate::fold::parts::{KeyKind, Made, TableState};
use crate::fold::sql::change::NewName;
use crate::fold::sql::named::Missing;
use crate::fold::sql::objects::Kind;
use crate::fold::sql::whole::CopiedTable;
use crate::fold::{Context, FoldErrorKind};

impl<M: Clone> Context<M> {
    /// Makes a table as another is: with its columns, indexes, checks and
    /// comments, and without its foreign keys.
    pub(super) fn sql_copy_table(
        &mut self,
        by: &M,
        copied: &CopiedTable,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = self.canonical(copied.name.table());
        let like = self.canonical(copied.like.table());

        if self.is_aside(copied.like.table()) {
            return self.unreadable();
        }

        let Some(at) = self.table(like)? else {
            return self.unreadable();
        };

        self.sql_make_table(name, copied.if_not_exists, |context| {
            let table = context.tables[at].clone();

            context.put_table(by, name, table.columns, table.comment, copied.docs.clone());

            let made = context.made(by);
            let Some(own) = context.tables.last_mut() else {
                return Ok(());
            };

            own.constraints = table.constraints;
            own.indexes = table.indexes;
            own.graves.partial = table.graves.partial;
            number_checks(own);
            own.marks_mut().for_each(|mark| {
                *mark = Made {
                    by: made.by.clone(),
                    since: mark.since,
                };
            });
            own.made = made;

            Ok(())
        })
    }

    /// Renames tables and views one after the other. A temporary table that
    /// has the name of one stays as it is.
    pub(super) fn sql_rename_tables(
        &mut self,
        by: &M,
        renamed: &[(Qualified, Qualified)],
    ) -> Result<(), FoldErrorKind<M>> {
        for (from, to) in renamed {
            let name = self.canonical(from.table());

            if self.find_table(name).is_none() && self.is_beside(name) {
                let to = NewName::Name(to.name.clone());

                let kind = Kind::Object(ObjectKind::View);

                self.rename_relation(by, from.table(), kind, &to, Missing::Refuse)?;
            } else {
                self.rename_table(by, name, self.canonical(to.table()))?;
            }
        }

        Ok(())
    }
}

/// Names the checks of `table` as new ones, whatever they were called.
fn number_checks<M>(table: &mut TableState<M>) {
    let checks = table
        .constraints
        .iter_mut()
        .filter(|own| own.kind == KeyKind::Check);

    for (number, own) in (1..).zip(checks) {
        own.name = Some(Numbered::Check.name(&table.name, number));
    }
}
