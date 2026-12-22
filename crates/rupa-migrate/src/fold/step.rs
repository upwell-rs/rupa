//! One plan, step by step, into the schema so far.

use rupa_core::schema::{SchemaOp, TypeKind};

use super::{Context, FoldError, FoldErrorKind};
use crate::{CatalogEntry, Engine, Operation, Plan};

impl<M: Clone> Context<M> {
    /// Folds `plan`, the plan of migration `by`.
    pub(crate) fn plan(&mut self, by: &M, plan: &Plan) -> Result<(), FoldError<M>> {
        for (index, operation) in plan.operations().iter().enumerate() {
            let folded = match operation {
                Operation::Schema(op) => self.step(by, op),
                Operation::Sql(_) | Operation::Native { .. } => self.unreadable(),
            };

            folded.map_err(|kind| FoldError {
                migration: by.clone(),
                step: index + 1,
                kind: Box::new(kind),
            })?;
        }

        Ok(())
    }

    /// Takes the step `op`, which ran. What contradicts the steps before it
    /// is no error here: a step rupa can't read came between, so the state is
    /// uncertain and `op` is taken on top of it. What it still refuses then
    /// has no effect on an enum, and is ignored.
    pub(crate) fn follow(&mut self, by: &M, op: &SchemaOp) {
        if self.step(by, op).is_err() {
            self.uncertain();

            let _ = self.step(by, op);
        }
    }

    /// Takes a body of migration `by`, which ran: the steps of `plan` it can
    /// read. Any other, and an imperative body, which has no plan, may have
    /// changed whatever is known.
    pub(crate) fn follow_body(&mut self, by: &M, plan: Option<&Plan>) {
        let Some(plan) = plan else {
            return self.uncertain();
        };

        for operation in plan.operations() {
            match operation {
                Operation::Schema(op) => self.follow(by, op),
                Operation::Sql(_) | Operation::Native { .. } => self.uncertain(),
            }
        }
    }

    /// Takes what `snapshot` stands for and its own body may not tell: the
    /// migrations it covers, out of `incrementals`. If all its steps can be
    /// read, they tell it all, and nothing is taken.
    pub(crate) fn follow_covered<'e>(
        &mut self,
        snapshot: &CatalogEntry,
        incrementals: impl Iterator<Item = &'e CatalogEntry>,
        by: impl Fn(&CatalogEntry) -> M,
    ) {
        if snapshot.plan.as_ref().is_some_and(is_readable) {
            return;
        }

        for entry in incrementals.filter(|entry| entry.version <= snapshot.version) {
            self.follow_body(&by(entry), entry.plan.as_ref());
        }

        self.uncertain();
        self.unknown.clear();
    }

    /// Folds one schema step. Steps on composite types change nothing
    /// outside PostgreSQL, and comments nothing on SQLite, where they run
    /// nothing or are refused before they run.
    pub(crate) fn step(&mut self, by: &M, op: &SchemaOp) -> Result<(), FoldErrorKind<M>> {
        let typed = self.engine == Engine::Postgres
            || op
                .custom_type()
                .is_some_and(|(_, kind)| kind == TypeKind::Enum);
        let commented = self.engine != Engine::Sqlite;

        match op {
            SchemaOp::CreateTable(table) => self.create_table(by, table),
            SchemaOp::DropTable(table) => self.drop_table(by, (*table).into()),
            SchemaOp::RenameTable { table, to } => self.rename_table(by, (*table).into(), to),
            SchemaOp::AddColumn { table, column } => self.add_column(by, (*table).into(), column),
            SchemaOp::DropColumn { table, column } => self.drop_column(by, (*table).into(), column),
            SchemaOp::RenameColumn { table, from, to } => {
                self.rename_column(by, (*table).into(), from, to)
            }
            SchemaOp::CreateIndex(index) => self.create_index(by, index),
            SchemaOp::DropIndex { table, name } => self.drop_index(by, (*table).into(), name),
            SchemaOp::AddConstraint { table, constraint } => {
                self.add_constraint(by, *table, constraint)
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.drop_constraint(by, (*table).into(), name, (*kind).into())
            }
            SchemaOp::CommentTable { table, comment } if commented => {
                self.comment_table((*table).into(), *comment)
            }
            SchemaOp::CommentColumn { table, column } if commented => {
                self.comment_column(by, (*table).into(), column)
            }
            SchemaOp::CreateType(ty) if typed => self.create_type(by, ty),
            SchemaOp::AlterType { ty, change } if typed => self.alter_type(by, *ty, change),
            SchemaOp::RenameType { ty, to, .. } if typed => self.rename_type(by, (*ty).into(), to),
            SchemaOp::DropType { ty, .. } if typed => self.drop_type(by, (*ty).into()),
            SchemaOp::CommentTable { .. }
            | SchemaOp::CommentColumn { .. }
            | SchemaOp::CreateType(_)
            | SchemaOp::AlterType { .. }
            | SchemaOp::RenameType { .. }
            | SchemaOp::DropType { .. } => Ok(()),
        }
    }
}

/// Whether every operation of `plan` is a schema step, so that a fold knows
/// all it does.
fn is_readable(plan: &Plan) -> bool {
    plan.operations()
        .iter()
        .all(|operation| matches!(operation, Operation::Schema(_)))
}
