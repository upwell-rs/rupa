//! One plan, step by step, into the schema so far.

use rupa_core::schema::{SchemaOp, TypeKind};

use super::{Context, FoldError, FoldErrorKind};
use crate::{Engine, Operation, Plan};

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
            SchemaOp::DropTable(table) => self.drop_table(by, *table),
            SchemaOp::RenameTable { table, to } => self.rename_table(by, *table, to),
            SchemaOp::AddColumn { table, column } => self.add_column(by, *table, column),
            SchemaOp::DropColumn { table, column } => self.drop_column(by, *table, column),
            SchemaOp::RenameColumn { table, from, to } => self.rename_column(by, *table, from, to),
            SchemaOp::CreateIndex(index) => self.create_index(by, index),
            SchemaOp::DropIndex { table, name } => self.drop_index(by, *table, name),
            SchemaOp::AddConstraint { table, constraint } => {
                self.add_constraint(by, *table, constraint)
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.drop_constraint(by, *table, name, *kind)
            }
            SchemaOp::CommentTable { table, comment } if commented => {
                self.comment_table(*table, *comment)
            }
            SchemaOp::CommentColumn { table, column } if commented => {
                self.comment_column(*table, column)
            }
            SchemaOp::CreateType(ty) if typed => self.create_type(by, ty),
            SchemaOp::AlterType { ty, change } if typed => self.alter_type(by, *ty, change),
            SchemaOp::RenameType { ty, to, .. } if typed => self.rename_type(by, *ty, to),
            SchemaOp::DropType { ty, .. } if typed => self.drop_type(by, *ty),
            SchemaOp::CommentTable { .. }
            | SchemaOp::CommentColumn { .. }
            | SchemaOp::CreateType(_)
            | SchemaOp::AlterType { .. }
            | SchemaOp::RenameType { .. }
            | SchemaOp::DropType { .. } => Ok(()),
        }
    }
}
