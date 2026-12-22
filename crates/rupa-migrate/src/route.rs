//! What the plans a target ran tell the next step where the engine has no
//! enum types: the labels a new column of an enum lists, and the columns a
//! step on the enum changes.

use rupa_core::DialectId;
use rupa_core::schema::SchemaOp;

use crate::catalog::{render, render_step};
use crate::fold::{Context, Mode};
use crate::{
    Catalog, Coverage, CoverageSource, Engine, EnumChange, Execution, HistoryEntry, Operation,
    Plan, ValidationError,
};

/// The enums and their columns as the plans so far left them. It follows
/// nothing on PostgreSQL, whose columns name a type that keeps its own
/// labels.
#[derive(Debug, Clone, Default)]
pub(crate) struct Route(Option<Context<()>>);

/// What a schema step sends.
#[derive(Debug)]
pub(crate) enum Sent {
    /// A script; empty if the engine has nothing to run.
    Script(String),
    /// A change of the columns of an enum.
    Columns(EnumChange),
}

impl Route {
    /// What `op` sends after the plans so far, on `dialect`.
    pub(crate) fn sent(&self, op: &SchemaOp, dialect: DialectId) -> Result<Sent, ValidationError> {
        if let Some(context) = &self.0
            && let Some(change) = context.enum_change(op)?
        {
            return Ok(Sent::Columns(change));
        }

        let sql = render_step(op, dialect, &|ty| self.0.as_ref()?.labels(ty))?;

        Ok(Sent::Script(sql))
    }

    /// Takes the step `op`, which ran. What contradicts the steps before it
    /// is no error here: a step rupa can't read came between, so the state is
    /// uncertain and `op` is taken on top of it. What it still refuses then
    /// has no effect on an enum, and is ignored.
    pub(crate) fn follow(&mut self, op: &SchemaOp) {
        if let Some(context) = &mut self.0
            && context.step(&(), op).is_err()
        {
            context.uncertain();

            let _ = context.step(&(), op);
        }
    }

    /// What a body sends: the operations of `plan` on `dialect`, which the
    /// route then follows, or opaque without a plan.
    pub(crate) fn execution(
        &mut self,
        plan: Option<&Plan>,
        dialect: DialectId,
    ) -> Result<Execution, ValidationError> {
        let Some(plan) = plan else {
            return Ok(Execution::Opaque);
        };
        let mut scripts = Vec::with_capacity(plan.operations().len());

        for operation in plan.operations() {
            let Operation::Schema(op) = operation else {
                scripts.push(render(operation, dialect)?);

                continue;
            };

            scripts.push(match self.sent(op, dialect)? {
                Sent::Script(sql) => sql,
                Sent::Columns(change) => change.preview(dialect),
            });
            self.follow(op);
        }

        Ok(Execution::Static(scripts))
    }

    /// Follows every schema step of `plan`, which ran.
    fn follow_plan(&mut self, plan: &Plan) {
        for operation in plan.operations() {
            if let Operation::Schema(op) = operation {
                self.follow(op);
            }
        }
    }
}

impl<M> Catalog<'_, M> {
    /// The route of a target with `history` and `coverage`: the plans that
    /// ran on it, or that its snapshot or adoption stands for, so that the
    /// next step does the same however the target got there.
    pub(crate) fn route(
        &self,
        history: &[HistoryEntry],
        coverage: Option<&Coverage>,
        dialect: DialectId,
    ) -> Route {
        let engine = [Engine::MySql, Engine::Sqlite]
            .into_iter()
            .find(|engine| engine.dialect() == dialect);
        let mut route = Route(engine.map(|engine| Context::new(engine, Mode::Check)));

        if engine.is_none() {
            return route;
        }

        let boundary = self.boundary(coverage);
        let snapshot = coverage
            .filter(|coverage| matches!(coverage.source, CoverageSource::Snapshot { .. }))
            .and_then(|_| {
                self.snapshots()
                    .find(|entry| Some(entry.version) == boundary)
            });
        let covered = self
            .incrementals()
            .filter(|entry| snapshot.is_none() && Some(entry.version) <= boundary);
        let installed = history
            .iter()
            .filter_map(|record| self.scheme.parse(&record.version).ok())
            .filter(|version| Some(*version) > boundary)
            .filter_map(|version| self.incrementals().find(|entry| entry.version == version));

        snapshot
            .into_iter()
            .chain(covered)
            .chain(installed)
            .filter_map(|entry| entry.plan.as_ref())
            .for_each(|plan| route.follow_plan(plan));

        route
    }
}

#[cfg(test)]
mod tests;
