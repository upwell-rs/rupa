//! The check that each migration of a catalog can follow the ones before
//! it, from the catalog alone, before a target is touched.

use std::collections::BTreeMap;

#[cfg(feature = "schema")]
use super::sql::Scripts;
use super::{Context, FoldError, Mode, PlanSource, Unknown};
#[cfg(feature = "schema")]
use crate::Plan;
use crate::catalog::CatalogEntry;
use crate::{Catalog, Engine, Reversal, Warning};

/// What each plan used that nothing told of, over every way a target can
/// come to it. Keyed by entry, since a snapshot shares its version with an
/// incremental, and plan.
type Unknowns = BTreeMap<(usize, PlanSource), Tally>;

/// What one plan used that nothing told of.
#[derive(Debug, Default)]
struct Tally {
    /// How often the plan was folded.
    runs: usize,
    /// Each of it, and in how many of the runs it was unknown.
    unknown: Vec<(Unknown, usize)>,
}

impl<M> Catalog<'_, M> {
    /// Folds the catalog's plans on `engine` the ways a target can run them:
    /// to each version, through every incremental or from each snapshot, and
    /// from there back through the down plans until one is missing.
    ///
    /// Pushes each name a step uses that no migration made, and each enum
    /// whose columns it may miss, to `warnings`, once per migration, in
    /// version order. A name some way to the step makes isn't one of them,
    /// while an enum is one if any way leaves its columns unknown, since
    /// only some targets miss the change then. What is used at or below the
    /// first snapshot isn't one either, and neither is an enum on the way
    /// past the snapshots: the migrations that tell of it may have been
    /// removed.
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
        let empty = self.empty(engine);
        let mut folded = walk(empty.clone(), &incrementals, &mut unknowns);
        let mut found = Vec::new();

        if covered.is_some() {
            for tally in unknowns.values_mut() {
                tally
                    .unknown
                    .retain(|(unknown, _)| matches!(unknown, Unknown::Name(_)));
            }
        }

        for base in self.snapshots() {
            let after = incrementals
                .iter()
                .copied()
                .filter(|entry| entry.version > base.version);
            let run: Vec<_> = std::iter::once(base).chain(after).collect();
            let mut start = empty.clone();

            start.follow_covered(base, incrementals.iter().copied(), |entry| {
                PlanSource::Up(entry.version)
            });

            folded = folded.and(walk(start, &run, &mut unknowns));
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

                for (unknown, runs) in tally.unknown {
                    if runs < tally.runs && matches!(unknown, Unknown::Name(_)) {
                        continue;
                    }

                    let warning = Warning::unknown(entry.version, engine.dialect(), unknown);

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

impl<M> Catalog<'_, M> {
    /// The empty schema each way starts from. It has the catalog's SQL read
    /// ahead, since a plan is folded many times.
    #[cfg(feature = "schema")]
    fn empty(&self, engine: Engine) -> Context<PlanSource> {
        let operations = self
            .incrementals()
            .chain(self.snapshots())
            .flat_map(|entry| [entry.plan.as_ref(), entry.down()])
            .flatten()
            .flat_map(Plan::operations);
        let scripts = operations.filter_map(|operation| operation.sql_on(engine));

        Context::new(engine, Mode::Check).reading(&Scripts::read(engine, scripts))
    }

    #[cfg(not(feature = "schema"))]
    const fn empty(&self, engine: Engine) -> Context<PlanSource> {
        Context::new(engine, Mode::Check)
    }
}

/// Folds `run` forward from the state `forward`, and from each version of it
/// the down plans back. A refused down plan ends only its own way back, so the names later
/// versions use are still found.
fn walk(
    mut forward: Context<PlanSource>,
    run: &[&CatalogEntry],
    unknowns: &mut Unknowns,
) -> Result<(), FoldError<PlanSource>> {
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
/// counts what it used that no migration told of.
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

    for unknown in used {
        match tally
            .unknown
            .iter_mut()
            .find(|(known, _)| *known == unknown)
        {
            Some((_, runs)) => *runs += 1,
            None => tally.unknown.push((unknown, 1)),
        }
    }

    folded
}
