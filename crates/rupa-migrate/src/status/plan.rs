use super::{Blocker, Status};
use crate::{
    ApplyOptions, Catalog, CatalogEntry, Init, Unfinished, ValidationError, Version, Warning,
};

/// What apply would do on a target: its status and the exact steps it
/// would run, if nothing blocks it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ApplyPlan<'c> {
    /// The target's status; apply runs `steps` only when its blockers are
    /// empty. Late blockers the options permit are moved to `late`.
    pub status: Status<'c>,
    /// The entries apply would run, in order: the snapshot that
    /// initializes a fresh target, if one is selected, then the pending
    /// incrementals.
    pub steps: Vec<Step<'c>>,
    /// The incrementals the selected snapshot covers, in version order;
    /// apply records them without running their bodies.
    pub covered: Vec<Version>,
    /// The pending versions below an installed version that the options
    /// permit; apply runs them with the other steps and reports them late.
    pub late: Vec<Version>,
    /// What the planned steps would do differently than written, in step
    /// order. An imperative body's are known only once it runs.
    pub warnings: Vec<Warning>,
}

/// What an apply runs, in order.
pub(crate) struct Schedule<'c> {
    /// The snapshot that initializes a fresh target, if one is selected.
    pub(crate) snapshot: Option<&'c CatalogEntry>,
    /// The incrementals to run after it, in version order.
    pub(crate) entries: Vec<&'c CatalogEntry>,
    /// Those below an installed version, which the options permit.
    pub(crate) late: Vec<Version>,
}

/// One pending entry apply would run: its identity, policy and body.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Step<'c> {
    /// The entry: version, checksum and metadata, policy included.
    pub entry: &'c CatalogEntry,
    /// What its body sends, without the parts that are committed.
    pub execution: Execution,
    /// The parts of its plan an earlier attempt committed, which apply
    /// doesn't run again.
    pub committed: usize,
    /// How many of the scripts each transaction runs, in order, if the plan
    /// runs in more than one ([`CatalogEntry::parts`]); empty otherwise.
    pub transactions: Vec<usize>,
}

impl<'c> Step<'c> {
    /// `entry`, which sends `execution` after its first `committed` parts.
    fn new(entry: &'c CatalogEntry, execution: Execution, committed: usize) -> Self {
        let transactions = match &entry.plan {
            Some(plan) if entry.parts() > 1 => {
                plan.parts().skip(committed).map(<[_]>::len).collect()
            }
            _ => Vec::new(),
        };

        Self {
            entry,
            execution,
            committed,
            transactions,
        }
    }
}

/// What a pending entry's body sends.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Execution {
    /// A planned body: one script per plan operation but commits, as apply
    /// sends them for the session's dialect. An operation that sends nothing there, such
    /// as the step that creates a type without types of one's own, has an
    /// empty one.
    Static(Vec<String>),
    /// A planned body like [`Static`](Self::Static), but with a step that
    /// changes the columns of an enum on MySQL. Each `MODIFY COLUMN` of it
    /// ends in `...`, where apply puts the rest of the column's definition
    /// as the server reports it then. Apply also leaves out what a column
    /// doesn't need, such as the `UPDATE` of a generated one. The scripts
    /// are to be read, not run.
    Partial(Vec<String>),
    /// An imperative Rust body, opaque until it runs.
    Opaque,
}

impl<M> Catalog<'_, M> {
    /// The steps an apply with `options` would run for `status`, rendered
    /// for the dialect `status` was classified on, whose checksums it
    /// compared.
    pub fn plan_for<'c>(
        &'c self,
        mut status: Status<'c>,
        options: &ApplyOptions,
    ) -> Result<ApplyPlan<'c>, ValidationError> {
        let initial = !status.initialized;
        let mut route = self.route(&status.history, status.coverage.as_ref(), status.dialect);
        let dialect = status.dialect;
        let Schedule {
            snapshot,
            entries,
            late,
        } = self.schedule(
            &status.pending,
            status.unfinished.as_ref(),
            initial,
            options,
            &mut status.blockers,
        );
        let resumed = self.resumed(status.unfinished.as_ref());
        let mut warnings = Vec::new();
        let steps = snapshot
            .into_iter()
            .chain(entries)
            .map(|entry| {
                let committed = match &status.unfinished {
                    Some(unfinished) if resumed == Some(entry.version) => unfinished.parts,
                    _ => 0,
                };
                let (execution, noted) =
                    route.execution(entry.version, entry.plan.as_ref(), committed, dialect)?;

                warnings.extend(noted);

                if snapshot.is_some_and(|snapshot| snapshot.version == entry.version) {
                    route = self.route_from(entry, dialect);
                }

                Ok(Step::new(entry, execution, committed))
            })
            .collect::<Result<Vec<_>, ValidationError>>()?;
        let covered = snapshot
            .map(|snapshot| snapshot.covered().collect())
            .unwrap_or_default();

        Ok(ApplyPlan {
            status,
            steps,
            covered,
            late,
            warnings,
        })
    }

    /// Selects from the `pending` incrementals what an apply with `options`
    /// runs, removing the late blockers it permits or leaves above its
    /// target version. On an `initial` target, which never recorded a
    /// completed installation or coverage, it prefers the newest snapshot at or below
    /// the target version whose covered incrementals are all pending, and
    /// runs only the incrementals above it. An `unfinished` one runs before
    /// the others, and has to be within the target version.
    pub(crate) fn schedule<'c>(
        &'c self,
        pending: &[&'c CatalogEntry],
        unfinished: Option<&Unfinished>,
        initial: bool,
        options: &ApplyOptions,
        blockers: &mut Vec<Blocker>,
    ) -> Schedule<'c> {
        let resumed = self.resumed(unfinished);
        let within = |version: Version| options.through.is_none_or(|through| version <= through);
        let covers_pending = |snapshot: &&CatalogEntry| {
            snapshot
                .covered()
                .all(|covered| pending.iter().any(|entry| entry.version == covered))
        };

        blockers.retain(
            |blocker| !matches!(blocker, Blocker::Late { version, .. } if !within(*version)),
        );

        if let (Some(unfinished), Some(version)) = (unfinished, resumed)
            && !within(version)
        {
            Blocker::unfinished(unfinished, blockers);
        }

        let mut late = options.order.permit(blockers);
        let snapshot = match options.init {
            Init::PreferSnapshot if initial && unfinished.is_none() => self
                .snapshots()
                .rev()
                .filter(|snapshot| within(snapshot.version))
                .find(covers_pending),
            Init::PreferSnapshot | Init::FullReplay => None,
        };
        let mut entries: Vec<_> = pending
            .iter()
            .copied()
            .filter(|entry| within(entry.version))
            .filter(|entry| snapshot.is_none_or(|snapshot| entry.version > snapshot.version))
            .collect();
        let below_installed = |version: Version| {
            self.incrementals()
                .filter(|entry| entry.version > version)
                .any(|entry| pending.iter().all(|other| other.version != entry.version))
        };

        entries.sort_by_key(|entry| Some(entry.version) != resumed);
        late.extend(resumed.filter(|version| below_installed(*version)));

        Schedule {
            snapshot,
            entries,
            late,
        }
    }
}
