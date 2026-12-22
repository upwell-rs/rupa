//! The check that each migration of a catalog can follow the ones before
//! it, from the catalog alone, before a target is touched.

use super::{Context, FoldError, Mode, PlanSource};
use crate::catalog::{CatalogEntry, snapshot};
use crate::{Catalog, Engine, Reversal, Warning};

impl<M> Catalog<'_, M> {
    /// Folds the catalog's plans on `engine` the ways a target can run them:
    /// every incremental in order and then every down plan back, and each
    /// snapshot with the incrementals after it. A target that ran some of
    /// them is at a point of one of these.
    ///
    /// Pushes each name a step uses that no migration made to `warnings`,
    /// once per migration, in version order.
    ///
    /// # Errors
    ///
    /// The first step that can't follow what the steps before it certainly
    /// leave behind.
    pub(crate) fn fold(
        &self,
        engine: Engine,
        warnings: &mut Vec<Warning>,
    ) -> Result<(), FoldError<PlanSource>> {
        let start = warnings.len();
        let incrementals: Vec<_> = self.incrementals().collect();

        walk(engine, &incrementals, warnings)?;

        for base in self.snapshots() {
            let run: Vec<_> = std::iter::once(base)
                .chain(
                    incrementals
                        .iter()
                        .copied()
                        .filter(|e| e.version > base.version),
                )
                .collect();

            walk(engine, &run, warnings)?;
        }

        let mut seen = Vec::new();

        warnings[start..].sort_by_key(Warning::version);
        warnings.retain(|warning| match warning {
            Warning::UnknownName { .. } if seen.contains(warning) => false,
            Warning::UnknownName { .. } => {
                seen.push(warning.clone());

                true
            }
            _ => true,
        });

        Ok(())
    }
}

/// Folds `run` forward and then its down plans back, until one is missing.
fn walk(
    engine: Engine,
    run: &[&CatalogEntry],
    warnings: &mut Vec<Warning>,
) -> Result<(), FoldError<PlanSource>> {
    let mut context = Context::new(engine, Mode::Check);

    for entry in run {
        match &entry.plan {
            Some(plan) => context.plan(&PlanSource::Up(entry.version), plan)?,
            None => context.uncertain(),
        }

        note(&mut context, entry, warnings);
    }

    for entry in run.iter().rev().filter(|entry| !snapshot(entry)) {
        match &entry.reversal {
            Reversal::Planned(plan) => context.plan(&PlanSource::Down(entry.version), plan)?,
            Reversal::Imperative => context.uncertain(),
            Reversal::Irreversible => break,
        }

        note(&mut context, entry, warnings);
    }

    Ok(())
}

/// Moves the names `entry` used that no migration made to `warnings`.
fn note<M>(context: &mut Context<M>, entry: &CatalogEntry, warnings: &mut Vec<Warning>) {
    warnings.extend(
        context
            .unknown
            .drain(..)
            .map(|object| Warning::UnknownName {
                version: entry.version,
                object,
            }),
    );
}
