//! A script, statement by statement, into the schema so far.

use std::sync::Arc;

use crate::Operation;
use crate::fold::refusal::Refusal;
use crate::fold::sql::change::Change;
use crate::fold::sql::{Extent, Script, Scripts};
use crate::fold::types::Drops;
use crate::fold::{Context, FoldError, FoldErrorKind, Mode, SqlStatement};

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

    /// Ends a migration: names stand for what they did before it, and its
    /// temporary tables are gone.
    pub(crate) fn end_migration(&mut self) {
        let left = self.reader.asides.end();

        self.remade.clear();

        if self.mode == Mode::Check {
            self.reader.left.extend(left);
        }

        if std::mem::take(&mut self.reader.opaque) {
            self.uncertain();
        }

        self.doubt_hidden();
    }

    /// Makes what is known uncertain if a temporary table may hide some of it:
    /// a step may have changed either.
    pub(in crate::fold) fn doubt_hidden(&mut self) {
        let left = &self.reader.left;

        self.reader.hiding |= self.tables.iter().any(|table| left.contains(&table.name));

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
            Change::CreateAside { name, called } => {
                if self.may_change(called) {
                    self.unreadable()?;
                }

                self.create_aside(name);

                Ok(())
            }
            Change::DropAsides(dropped) => self.sql_drop_asides(dropped),
            Change::DropSequences(dropped) => {
                if dropped.drops == Drops::Cascade {
                    let names: Vec<_> = dropped.names.iter().map(|own| own.name.clone()).collect();

                    self.sql_drop_named(&names)?;
                }

                self.drop_asides(dropped);

                Ok(())
            }
            Change::RenameAside(renamed) => self.sql_rename_aside(renamed),
            Change::CreateFunction(function) => {
                self.reader.functions.push(function.clone());

                Ok(())
            }
            Change::DropNamed(names) => self.sql_drop_named(names),
            Change::RenameNamed(former) => {
                self.reader.rename_function(former);

                Ok(())
            }
            Change::DropSchemas(schemas) => self.sql_schemas(schemas, None),
            Change::RenameSchema { name, to } => {
                self.sql_schemas(std::slice::from_ref(name), Some(to))
            }
            Change::CreateSchema => {
                if self.mode == Mode::Check {
                    self.uncertain();
                }

                Ok(())
            }
        }
    }
}
