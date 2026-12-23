//! What the plans a target ran tell the next step: what a type is that it only
//! names, and where the engine has no enum types, the labels a new column of an
//! enum lists and the columns a step on the enum changes.

use rupa_core::DialectId;
use rupa_core::schema::SchemaOp;

use crate::catalog::{render, render_step};
use crate::fold::{Context, Mode, Unknown};
use crate::warning::{self, Warning};
use crate::{
    Catalog, CatalogEntry, Coverage, CoverageSource, Engine, EnumChange, Execution, HistoryEntry,
    Operation, Plan, ValidationError, Version,
};

/// The types and their columns as the plans so far left them. It follows
/// nothing for a dialect that isn't an [`Engine`]'s.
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
    /// The route of a target of `dialect` on which `entries` ran.
    fn of<'e>(entries: impl IntoIterator<Item = &'e CatalogEntry>, dialect: DialectId) -> Self {
        let engine = Engine::ALL
            .into_iter()
            .find(|engine| engine.dialect() == dialect);
        let mut route = Self(engine.map(|engine| Context::new(engine, Mode::Check)));

        route.follow_bodies(entries);

        route
    }

    /// Follows the up bodies of `entries`, which ran in that order.
    fn follow_bodies<'e>(&mut self, entries: impl IntoIterator<Item = &'e CatalogEntry>) {
        if let Some(context) = &mut self.0 {
            for entry in entries {
                context.follow_body(&(), entry.plan.as_ref(), &[]);
            }

            context.unknown.clear();
        }
    }

    /// What `op` sends after the plans so far, on `dialect`.
    pub(crate) fn sent(&self, op: &SchemaOp, dialect: DialectId) -> Result<Sent, ValidationError> {
        if let Some(context) = &self.0
            && let Some(change) = context.enum_change(op)?
        {
            return Ok(Sent::Columns(change));
        }

        let sql = render_step(op, dialect, &|ty| self.0.as_ref()?.current(ty))?;

        Ok(Sent::Script(sql))
    }

    /// Takes the step `op` of migration `version`, which ran, and returns
    /// what it did differently than written on `dialect`.
    pub(crate) fn follow(
        &mut self,
        version: Version,
        op: &SchemaOp,
        dialect: DialectId,
    ) -> Option<Warning> {
        let missed = self.0.as_mut().and_then(|context| {
            context.follow(&(), op);

            std::mem::take(&mut context.unknown)
                .into_iter()
                .find(|unknown| matches!(unknown, Unknown::Columns(_)))
        });

        warning::skipped(version, op, dialect)
            .or_else(|| missed.map(|missed| Warning::unknown(version, dialect, missed)))
    }

    /// Something rupa can't read ran, which may have changed whatever the
    /// plans so far left.
    pub(crate) fn uncertain(&mut self) {
        if let Some(context) = &mut self.0 {
            context.uncertain();
        }
    }

    /// Takes the script `sql`, which ran.
    pub(crate) fn script(&mut self, sql: &str) {
        if let Some(context) = &mut self.0 {
            context.follow_script(&(), sql);
            context.unknown.clear();
        }
    }

    /// Ends the transaction or body that ran.
    pub(crate) fn end(&mut self) {
        if let Some(context) = &mut self.0 {
            context.end_migration();
        }
    }

    /// Takes `part` of the plan of migration `version`, which an earlier run
    /// committed on `dialect`, and returns what it did differently than
    /// written.
    pub(crate) fn skip(
        &mut self,
        version: Version,
        part: &[Operation],
        dialect: DialectId,
    ) -> Result<Vec<Warning>, ValidationError> {
        let mut warnings = Vec::new();

        for operation in part {
            match operation {
                Operation::Schema(op) => warnings.extend(self.follow(version, op, dialect)),
                _ => self.script(&render(operation, dialect)?),
            }
        }

        self.end();

        Ok(warnings)
    }

    /// What the body of migration `version` sends: the operations of `plan`
    /// on `dialect` without its first `committed` parts, or opaque without
    /// one; and what they do differently than written. The route then
    /// follows it.
    pub(crate) fn execution(
        &mut self,
        version: Version,
        plan: Option<&Plan>,
        committed: usize,
        dialect: DialectId,
    ) -> Result<(Execution, Vec<Warning>), ValidationError> {
        let Some(plan) = plan else {
            self.uncertain();

            return Ok((Execution::Opaque, Vec::new()));
        };
        let mut scripts = Vec::with_capacity(plan.operations().len());
        let mut warnings = Vec::new();
        let mut partial = false;

        for (index, part) in plan.parts().enumerate() {
            if index < committed {
                warnings.extend(self.skip(version, part, dialect)?);

                continue;
            }

            for operation in part {
                let Operation::Schema(op) = operation else {
                    let sql = render(operation, dialect)?;

                    self.script(&sql);
                    scripts.push(sql);

                    continue;
                };
                let script = match self.sent(op, dialect)? {
                    Sent::Script(sql) => sql,
                    Sent::Columns(change) => {
                        let sql = change.preview(dialect);

                        partial |= dialect == DialectId::MySql && !sql.is_empty();

                        sql
                    }
                };

                scripts.push(script);
                warnings.extend(self.follow(version, op, dialect));
            }

            self.end();
        }

        let execution = if partial {
            Execution::Partial(scripts)
        } else {
            Execution::Static(scripts)
        };

        Ok((execution, warnings))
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
        let boundary = self.boundary(coverage);
        let snapshot = coverage
            .filter(|coverage| matches!(coverage.source, CoverageSource::Snapshot { .. }))
            .and_then(|_| {
                self.snapshots()
                    .find(|entry| Some(entry.version) == boundary)
            });
        let mut route = match snapshot {
            Some(snapshot) => self.route_from(snapshot, dialect),
            None => {
                let covered = self
                    .incrementals()
                    .filter(|entry| Some(entry.version) <= boundary);

                Route::of(covered, dialect)
            }
        };
        let installed = history
            .iter()
            .filter_map(|record| self.scheme.parse(&record.version).ok())
            .filter(|version| Some(*version) > boundary)
            .filter_map(|version| self.incrementals().find(|entry| entry.version == version));

        route.follow_bodies(installed);

        route
    }

    /// The route of a target that `snapshot` initialized. Where rupa can't
    /// read all of its body, or its SQL doesn't name the enums, the migrations
    /// it covers tell what it made.
    pub(crate) fn route_from(&self, snapshot: &CatalogEntry, dialect: DialectId) -> Route {
        let plan = snapshot.plan.as_ref();
        let Route(empty) = Route::of([], dialect);

        Route(empty.map(|empty| {
            empty
                .covered_by(snapshot, self.incrementals(), |_| ())
                .replaced_by(plan, &[])
        }))
    }
}

#[cfg(test)]
mod tests;
