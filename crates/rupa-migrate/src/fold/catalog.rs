//! The check that each migration of a catalog can follow the ones before
//! it, from the catalog alone, before a target is touched.

use std::collections::BTreeMap;

use super::{Context, FoldError, Mode, PlanSource, SchemaObject};
use crate::catalog::CatalogEntry;
use crate::{Catalog, Engine, Reversal, Warning};

/// The names each plan used that nothing made, over every way a target can
/// come to it. Keyed by entry, since a snapshot shares its version with an
/// incremental, and plan.
type Unknowns = BTreeMap<(usize, PlanSource), Tally>;

/// The names one plan used that nothing made.
#[derive(Debug, Default)]
struct Tally {
    /// How often the plan was folded.
    runs: usize,
    /// Each name, and in how many of the runs it was unknown.
    names: Vec<(SchemaObject, usize)>,
}

impl<M> Catalog<'_, M> {
    /// Folds the catalog's plans on `engine` the ways a target can run them:
    /// to each version, through every incremental or from each snapshot, and
    /// from there back through the down plans until one is missing.
    ///
    /// Pushes each name a step uses that no migration made to `warnings`,
    /// once per migration, in version order. A name some way to the step
    /// makes isn't one of them, and neither is one used at or below the
    /// first snapshot: the migrations that made it may have been removed.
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
        let incrementals: Vec<_> = self.incrementals().collect();
        let covered = self.snapshots().next().map(|first| first.version);
        let mut unknowns = Unknowns::new();
        let mut folded = walk(engine, &incrementals, &mut unknowns);
        let mut found = Vec::new();

        for base in self.snapshots() {
            let after = incrementals
                .iter()
                .copied()
                .filter(|entry| entry.version > base.version);
            let run: Vec<_> = std::iter::once(base).chain(after).collect();

            folded = folded.and(walk(engine, &run, &mut unknowns));
        }

        for entry in self.snapshots().chain(
            incrementals
                .iter()
                .copied()
                .filter(|entry| Some(entry.version) > covered),
        ) {
            for source in [
                PlanSource::Up(entry.version),
                PlanSource::Down(entry.version),
            ] {
                let Some(tally) = unknowns.remove(&(entry.index, source)) else {
                    continue;
                };

                for (object, _) in tally.names.into_iter().filter(|(_, n)| *n == tally.runs) {
                    let warning = Warning::UnknownName {
                        version: entry.version,
                        object,
                    };

                    if !found.contains(&warning) {
                        found.push(warning);
                    }
                }
            }
        }

        found.sort_by_key(Warning::version);
        warnings.append(&mut found);

        folded
    }
}

/// Folds `run` forward, and from each version of it the down plans back.
/// A refused down plan ends only its own way back, so the names later
/// versions use are still found.
fn walk(
    engine: Engine,
    run: &[&CatalogEntry],
    unknowns: &mut Unknowns,
) -> Result<(), FoldError<PlanSource>> {
    let mut forward = Context::new(engine, Mode::Check);
    let mut folded = Ok(());

    for (index, entry) in run.iter().enumerate() {
        let up = fold(&mut forward, entry, PlanSource::Up(entry.version), unknowns);

        if up.is_err() {
            return folded.and(up);
        }

        if entry.reversal != Reversal::Irreversible {
            folded = folded.and(back(forward.clone(), &run[..=index], unknowns));
        }
    }

    folded
}

/// Folds the down plans of `run` from its end, until one is missing.
fn back(
    mut context: Context<PlanSource>,
    run: &[&CatalogEntry],
    unknowns: &mut Unknowns,
) -> Result<(), FoldError<PlanSource>> {
    run.iter()
        .rev()
        .take_while(|entry| entry.reversal != Reversal::Irreversible)
        .try_for_each(|entry| {
            fold(
                &mut context,
                entry,
                PlanSource::Down(entry.version),
                unknowns,
            )
        })
}

/// Folds the plan of `entry` that `source` names, if that body is one, and
/// counts the names it used that no migration made.
fn fold(
    context: &mut Context<PlanSource>,
    entry: &CatalogEntry,
    source: PlanSource,
    unknowns: &mut Unknowns,
) -> Result<(), FoldError<PlanSource>> {
    let plan = match source {
        PlanSource::Up(_) => entry.plan.as_ref(),
        PlanSource::Down(_) => entry.down(),
    };
    let tally = unknowns.entry((entry.index, source)).or_default();
    let folded = match plan {
        Some(plan) => context.plan(&source, plan),
        None => {
            context.uncertain();

            Ok(())
        }
    };
    let used = std::mem::take(&mut context.unknown);

    tally.runs += 1;

    for object in used {
        match tally.names.iter_mut().find(|(known, _)| *known == object) {
            Some((_, runs)) => *runs += 1,
            None => tally.names.push((object, 1)),
        }
    }

    folded
}
