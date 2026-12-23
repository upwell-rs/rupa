//! A script, statement by statement, into the schema so far.

use std::sync::Arc;

use crate::Operation;
use crate::fold::expression::is_any;
use crate::fold::refusal::Refusal;
use crate::fold::sql::change::Change;
use crate::fold::sql::{Extent, Script, Scripts};
use crate::fold::{Context, FoldError, FoldErrorKind, Mode, SqlStatement, SyntaxError};

/// The keywords of statements that write rows, which not every engine's reader
/// tells from one that changes nothing.
const WRITES: [&str; 6] = ["COPY", "DELETE", "INSERT", "MERGE", "REPLACE", "UPDATE"];

/// Whether the statement `sql` may write rows: one of the keywords is anywhere
/// in it, since a comment, `WITH` or `EXPLAIN` can come before.
fn writes(sql: &str) -> bool {
    sql.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| is_any(word, &WRITES))
}

impl<M: Clone> Context<M> {
    /// Takes scripts read ahead, which the fold then doesn't read again.
    pub(crate) fn reading(mut self, scripts: &Arc<Scripts>) -> Self {
        self.reader.scripts = Some(Arc::clone(scripts));

        self
    }

    /// Folds the SQL of `operation`, which migration `by` runs.
    pub(in crate::fold) fn sql(&mut self, by: &M, operation: &Operation) -> Result<(), Refusal<M>> {
        match operation.sql_on(self.engine) {
            Some(sql) => self.each_change(sql, Extent::Part, |context, change| {
                context.change(by, change)
            }),
            None => Ok(self.unreadable()?),
        }
    }

    /// Takes the SQL of `operation`, which ran, as
    /// [`follow`](Self::follow) takes a step.
    pub(in crate::fold) fn follow_sql(&mut self, by: &M, operation: &Operation) {
        match operation.sql_on(self.engine) {
            Some(sql) => self.follow_script(by, sql),
            None => self.uncertain(),
        }
    }

    /// Folds `sql`, the script of migration `by`.
    pub(in crate::fold) fn script(
        &mut self,
        by: &M,
        sql: &str,
        extent: Extent,
    ) -> Result<(), FoldError<M>> {
        let folded = self.each_change(sql, extent, |context, change| context.change(by, change));

        self.end_migration();

        folded.map_err(|refusal| FoldError {
            migration: by.clone(),
            step: None,
            statement: refusal.statement,
            kind: refusal.kind,
        })
    }

    /// Whether names may stand for other things until the migration ends, so
    /// that the rest of it can't be followed.
    pub(crate) const fn is_opaque(&self) -> bool {
        self.reader.opaque
    }

    /// An empty schema that reads SQL as this one does.
    pub(in crate::fold) fn beside(&self, mode: Mode) -> Self {
        let mut beside = Self::new(self.engine, mode);

        beside.reader.scripts.clone_from(&self.reader.scripts);

        beside
    }

    /// Takes the script `sql` of migration `by`, which ran, as
    /// [`follow`](Self::follow) takes a step.
    pub(crate) fn follow_script(&mut self, by: &M, sql: &str) {
        self.followed = true;

        let followed = self.each_change(sql, Extent::Part, |context, change| {
            if context.change(by, change).is_err() {
                context.uncertain();

                let _ = context.change(by, change);
            }

            Ok(())
        });

        if followed.is_err() {
            self.uncertain();
        }
    }

    /// Takes each statement of `sql` with `take`, until one of them is
    /// refused.
    fn each_change(
        &mut self,
        sql: &str,
        extent: Extent,
        mut take: impl FnMut(&mut Self, &Change) -> Result<(), FoldErrorKind<M>>,
    ) -> Result<(), Refusal<M>> {
        let ahead = self.reader.scripts.clone();
        let read;
        let ahead = ahead.as_deref().filter(|_| extent == Extent::Part);
        let script = match ahead.and_then(|scripts| scripts.get(sql)) {
            Some(script) => script,
            None => {
                read = Script::read(self.engine, sql, extent);

                &read
            }
        };
        let statements = match script {
            Ok(Script(statements)) => statements,
            Err(error) if self.mode == Mode::Fold => {
                return Err(Refusal {
                    statement: error.at().map(|at| SqlStatement::at(self.engine, sql, at)),
                    kind: Box::new(FoldErrorKind::Script(*error)),
                });
            }
            Err(_) => return Ok(self.unreadable()?),
        };

        for statement in statements {
            if !self.begin_step() {
                break;
            }

            self.follow_rows(&sql[statement.range.clone()], &statement.change);

            let taken = match &statement.change {
                Ok(change) => take(self, change),
                Err(error) if self.mode == Mode::Fold => Err(FoldErrorKind::Syntax(error.clone())),
                Err(_) => self.unreadable(),
            };

            taken.map_err(|kind| {
                let shown =
                    SqlStatement::new(self.engine, sql, statement.line, statement.range.clone());

                Refusal {
                    statement: Some(shown),
                    kind: Box::new(kind),
                }
            })?;
        }

        Ok(())
    }

    /// Takes what the statement `sql`, which is `change`, may copy. SQL that
    /// can't be read makes everything uncertain, and that takes it. A view,
    /// trigger or the like can do so later, through SQL that only names that.
    fn follow_rows(&mut self, sql: &str, change: &Result<Change, SyntaxError>) {
        match change {
            Ok(Change::Data(called)) if self.may_change(called) => self.move_rows(None),
            Ok(Change::Data(_) | Change::Query(_) | Change::Nothing) if writes(sql) => {
                self.move_rows(Some(sql))
            }
            Ok(Change::CreateObject(_) | Change::CreateResting(_)) => {
                self.move_rows(Some(sql));
                self.relays.push_str(&sql.to_ascii_lowercase());
                self.relays.push('\n');
            }
            _ => {}
        }
    }

    /// Ends a migration: names stand for what they did before it, and its
    /// temporary tables are gone.
    pub(crate) fn end_migration(&mut self) {
        let left = self.reader.objects.end();

        self.remade.clear();
        self.forget_gone();

        if self.mode == Mode::Check {
            self.reader.left.extend(left);
        }

        if std::mem::take(&mut self.reader.opaque) {
            self.uncertain();
        }

        self.doubt_hidden();
    }

    /// Makes what is known uncertain if something temporary may hide some of it:
    /// a step may have changed either.
    pub(in crate::fold) fn doubt_hidden(&mut self) {
        let left = &self.reader.left;
        let hidden = |name: &str| left.iter().any(|own| own.eq_ignore_ascii_case(name));

        self.reader.hiding |= self.tables.iter().any(|table| hidden(&table.name))
            || self.reader.objects.may_hide(hidden);

        if self.reader.hiding {
            self.uncertain();
        }
    }

    fn change(&mut self, by: &M, change: &Change) -> Result<(), FoldErrorKind<M>> {
        match change {
            Change::Nothing => Ok(()),
            Change::Query(called) => {
                if self.may_change(called) {
                    self.unreadable()?;
                }

                Ok(())
            }
            Change::Data(called) => {
                if self.mode == Mode::Check && self.may_change(called) {
                    self.uncertain();
                }

                Ok(())
            }
            Change::CreateResting(words) => {
                self.reader.resting.extend_from_slice(words);

                Ok(())
            }
            Change::Unreadable => self.unreadable(),
            Change::SearchPath => {
                self.unreadable()?;
                self.reader.opaque = true;

                Ok(())
            }
            Change::CreateTable(table) => self.sql_table(by, table),
            Change::DropTables(dropped) => self.sql_drop_tables(by, dropped),
            Change::AlterTable(altered) => self.sql_alter_table(by, altered),
            Change::CopyTable(copied) => self.sql_copy_table(by, copied),
            Change::Table(change) => self.sql_change_table(by, change),
            Change::RenameTables(renamed) => self.sql_rename_tables(by, renamed),
            Change::CreateIndex(index) => self.sql_index(by, index),
            Change::DropIndexes(dropped) => self.sql_drop_indexes(by, dropped),
            Change::RenameIndex(renamed) => self.sql_rename_index(by, renamed),
            Change::CreateType(ty) => self.sql_type(by, ty),
            Change::AlterType { name, change } => self.sql_alter_type(by, name, change),
            Change::DropTypes(dropped) => self.sql_drop_types(by, dropped),
            Change::Comment { on, text } => self.sql_comment(on, text.as_deref()),
            Change::CreateObject(new) => self.sql_create_object(by, new),
            Change::DropObjects(dropped) => self.sql_drop_objects(by, dropped),
            Change::RenameObject(renamed) => self.sql_rename_object(by, renamed),
            Change::AlterObject(altered) => self.sql_alter_object(by, altered),
        }
    }
}
