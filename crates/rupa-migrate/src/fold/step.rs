//! One plan, step by step, into the schema so far.

use rupa_core::ir::TableRef;
use rupa_core::schema::{SchemaOp, TypeKind, TypeRef};

use super::names::{Name, Qualified};
use super::refusal::Refusal;
use super::types::Drops;
use super::{Context, FoldError, FoldErrorKind, Mode};
use crate::{Engine, EntityAttributes, Operation, Plan};

impl<M: Clone> Context<M> {
    /// Folds `plan`, the plan of migration `by`. Each of its transactions is
    /// read as a migration of its own. `attributes` is what it says of the
    /// generated code.
    pub(crate) fn plan(
        &mut self,
        by: &M,
        plan: &Plan,
        attributes: &[EntityAttributes],
    ) -> Result<(), FoldError<M>> {
        let folded = self.steps(by, plan, attributes);

        self.end_migration();

        folded
    }

    fn steps(
        &mut self,
        by: &M,
        plan: &Plan,
        attributes: &[EntityAttributes],
    ) -> Result<(), FoldError<M>> {
        let operations = plan.operations();

        for (index, operation) in operations.iter().enumerate() {
            self.marked(by, attributes, |after| after == index)?;

            if *operation != Operation::Commit && !self.begin_step() {
                continue;
            }

            let folded = match operation {
                Operation::Schema(op) => self.step(by, op).map_err(Refusal::from),
                Operation::Sql(_) | Operation::Native { .. } => self.sql(by, operation),
                Operation::Commit => {
                    self.end_migration();

                    Ok(())
                }
            };

            folded.map_err(|refusal| FoldError {
                migration: by.clone(),
                step: Some(index + 1),
                attribute: None,
                statement: refusal.statement,
                kind: refusal.kind,
            })?;
        }

        self.marked(by, attributes, |after| after >= operations.len())
    }

    /// Takes those of `attributes` whose place in the plan `here` picks.
    fn marked(
        &mut self,
        by: &M,
        attributes: &[EntityAttributes],
        here: impl Fn(usize) -> bool,
    ) -> Result<(), FoldError<M>> {
        let picked = attributes
            .iter()
            .enumerate()
            .filter(|(_, given)| here(given.after));

        for (index, given) in picked {
            self.mark(given).map_err(|kind| FoldError {
                migration: by.clone(),
                step: None,
                attribute: Some(index),
                statement: None,
                kind: kind.into(),
            })?;
        }

        Ok(())
    }

    /// Whether the next step or statement of a migration can be followed, and
    /// what has to be doubted before it is.
    pub(super) fn begin_step(&mut self) -> bool {
        if self.is_opaque() {
            return false;
        }

        self.doubt_hidden();
        self.forget_gone();

        true
    }

    /// The table a step names.
    pub(super) fn table_name(&self, table: TableRef) -> Name<'static> {
        self.canonical(table.into())
    }

    /// The type a step names, under the name it is known by.
    pub(super) fn type_name(&self, ty: TypeRef) -> Qualified {
        Qualified::from(self.known_as(self.canonical(ty.into())))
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
    /// changed whatever is known. `attributes` is what the migration says of
    /// the generated code.
    pub(crate) fn follow_body(
        &mut self,
        by: &M,
        plan: Option<&Plan>,
        attributes: &[EntityAttributes],
    ) {
        self.followed = true;

        let Some(plan) = plan else {
            return self.uncertain();
        };

        let operations = plan.operations();

        for (index, operation) in operations.iter().enumerate() {
            self.follow_marks(attributes, |after| after == index);

            if *operation != Operation::Commit && !self.begin_step() {
                continue;
            }

            match operation {
                Operation::Schema(op) => self.follow(by, op),
                Operation::Sql(_) | Operation::Native { .. } => self.follow_sql(by, operation),
                Operation::Commit => self.end_migration(),
            }
        }

        self.follow_marks(attributes, |after| after >= operations.len());
        self.end_migration();
    }

    /// Takes those of `attributes` whose place in a plan that ran `here`
    /// picks. One of a table or column that is gone has nothing to say.
    fn follow_marks(&mut self, attributes: &[EntityAttributes], here: impl Fn(usize) -> bool) {
        for given in attributes.iter().filter(|given| here(given.after)) {
            let _ = self.mark(given);
        }
    }

    /// Whether a fold of `plan`, the plan of `by`, knows all it does.
    pub(super) fn tells_all(&self, by: &M, plan: &Plan) -> bool {
        let mut alone = self.beside(Mode::Check);

        only_steps(plan) || (alone.plan(by, plan, &[]).is_ok() && alone.epoch == 0)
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

        if self.step_aside(by, op)? {
            return Ok(());
        }

        if let SchemaOp::CommentColumn { table, column } = op {
            self.hear_again(self.table_name(*table), column);
        }

        match op {
            SchemaOp::CreateTable(table) => self.create_table(by, table),
            SchemaOp::DropTable(table) => self.drop_table(by, self.table_name(*table)),
            SchemaOp::RenameTable { table, to } => {
                let table = self.table_name(*table);

                self.rename_table(by, table, Name { name: to, ..table })
            }
            SchemaOp::AddColumn { table, column } => {
                self.add_column(by, self.table_name(*table), column)
            }
            SchemaOp::DropColumn { table, column } => {
                self.drop_column(by, self.table_name(*table), column)
            }
            SchemaOp::RenameColumn { table, from, to } => {
                self.rename_column(by, self.table_name(*table), from, to)
            }
            SchemaOp::CreateIndex(index) => self.create_index(by, index),
            SchemaOp::DropIndex { table, name } => {
                self.drop_index(by, self.table_name(*table), name)
            }
            SchemaOp::AddConstraint { table, constraint } => {
                self.add_constraint(by, *table, constraint)
            }
            SchemaOp::DropConstraint { table, name, kind } => {
                self.drop_constraint(by, self.table_name(*table), name, (*kind).into())
            }
            SchemaOp::CommentTable { table, comment } if commented => {
                self.comment_table(self.table_name(*table), *comment)
            }
            SchemaOp::CommentColumn { table, column } if commented => {
                self.comment_column(by, self.table_name(*table), column)
            }
            SchemaOp::CreateType(ty) if typed => self.create_type(by, ty),
            SchemaOp::AlterType { ty, change } if typed => self.alter_type(by, *ty, change),
            SchemaOp::RenameType { ty, to, .. } if typed => {
                let ty = self.type_name(*ty);

                self.rename_type(
                    by,
                    ty.ty(),
                    Name {
                        name: to,
                        ..ty.ty()
                    },
                )
            }
            SchemaOp::DropType { ty, .. } if typed => {
                let ty = self.type_name(*ty);

                self.drop_types(by, &[ty], Drops::Alone)
            }
            SchemaOp::CommentTable { .. }
            | SchemaOp::CommentColumn { .. }
            | SchemaOp::CreateType(_)
            | SchemaOp::AlterType { .. }
            | SchemaOp::RenameType { .. }
            | SchemaOp::DropType { .. } => Ok(()),
        }
    }
}

/// Whether `plan` runs nothing but schema steps, which say of each column
/// which enum it is of.
pub(super) fn only_steps(plan: &Plan) -> bool {
    plan.operations()
        .iter()
        .all(|operation| matches!(operation, Operation::Schema(_) | Operation::Commit))
}
