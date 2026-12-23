//! What a target and its catalog look like to people.

use super::{line, short};
use crate::commands::unfinished::total;
use crate::{
    Attempt, Blocker, CatalogEntry, Classification, Coverage, CoverageSource, Direction, Exclusion,
    Execution, HistoryEntry, MigrationKind, Reversal, Status, Step, Undo, Unfinished,
};

pub(super) fn status(out: &mut String, status: &Status<'_>) {
    let classification = match status.classification {
        Classification::Fresh => "fresh",
        Classification::Managed => "managed",
        Classification::Unmanaged => "unmanaged",
        Classification::Uncertain => "uncertain",
    };
    let exclusion = match status.exclusion {
        Exclusion::Free => "free",
        Exclusion::Locked => "locked by a live runner",
        Exclusion::Claimed => "claimed by a SQLite owner",
    };
    let initialized = if status.initialized {
        "initialized"
    } else {
        "never initialized"
    };

    line(
        out,
        1,
        format_args!("target: {classification}, {initialized}, exclusion {exclusion}"),
    );

    if !status.history.is_empty() {
        line(out, 1, format_args!("installed:"));

        for entry in &status.history {
            history(out, entry);
        }
    }

    if let Some(coverage) = &status.coverage {
        self::coverage(out, coverage);
    }

    if !status.attempts.is_empty() {
        line(out, 1, format_args!("running attempts:"));

        for attempt in &status.attempts {
            line(out, 2, format_args!("{}", self::attempt(attempt)));
        }
    }

    if let Some(left) = &status.unfinished {
        unfinished(out, left, total(status));
    }

    if status.pending.is_empty() {
        line(out, 1, format_args!("pending: none"));
    } else {
        line(out, 1, format_args!("pending:"));

        for entry in &status.pending {
            line(out, 2, format_args!("{}", self::entry(entry)));
        }
    }

    blockers(out, &status.blockers);
}

/// Says how far the migration of `left` got, of `total` parts if its plan is
/// known.
pub(super) fn unfinished(out: &mut String, left: &Unfinished, total: Option<usize>) {
    let committed = match total {
        Some(total) => format!("{} of {total} parts", left.parts),
        None => format!("{} parts", left.parts),
    };

    line(
        out,
        1,
        format_args!(
            "unfinished: {} ({}), attempt {}, {committed} committed; the next apply continues it",
            left.version,
            short(&left.checksum),
            left.attempt
        ),
    );
}

fn history(out: &mut String, entry: &HistoryEntry) {
    line(
        out,
        2,
        format_args!(
            "#{} {} {} {}",
            entry.installation_rank,
            entry.version,
            entry.provenance.as_str(),
            short(&entry.checksum)
        ),
    );
}

fn coverage(out: &mut String, coverage: &Coverage) {
    let source = match coverage.source {
        CoverageSource::Snapshot {
            installation_rank,
            provenance,
            ..
        } => format!(
            "snapshot {} (#{installation_rank}, {})",
            coverage.boundary,
            provenance.as_str()
        ),
        CoverageSource::Adoption { id } => {
            format!("adoption through {} (event {id})", coverage.boundary)
        }
    };
    let members = coverage
        .members
        .iter()
        .map(|member| member.version.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    line(out, 1, format_args!("covered by {source}: {members}"));
}

fn attempt(attempt: &Attempt) -> String {
    let direction = match attempt.direction {
        Direction::Up => "up".to_owned(),
        Direction::Down { undoes } => format!("down, undoing #{undoes}"),
    };
    let kind = match attempt.kind {
        MigrationKind::Incremental => "",
        MigrationKind::Snapshot => " snapshot",
    };

    format!(
        "attempt {}: {}{kind} {direction}, {}",
        attempt.id,
        attempt.version,
        attempt.policy.as_str()
    )
}

fn entry(entry: &CatalogEntry) -> String {
    let kind = match entry.metadata.kind {
        MigrationKind::Incremental => "",
        MigrationKind::Snapshot => "snapshot ",
    };
    let reversible = match entry.reversal {
        Reversal::Irreversible => "",
        Reversal::Planned(_) | Reversal::Imperative => ", reversible",
    };
    let source = match (entry.source, entry.body_checksummed()) {
        (Some(path), true) => format!(" [{path}]"),
        (Some(path), false) => format!(" [{path}; code not checksummed]"),
        (None, true) => String::new(),
        (None, false) => " [code not checksummed]".to_owned(),
    };

    format!(
        "{kind}{} ({}{reversible}){source}",
        entry.version,
        entry.metadata.policy.as_str()
    )
}

/// A body a plan would run, and how its transactions split its scripts.
pub(super) struct Body<'a> {
    /// The rank of the installation it undoes, for a revert.
    rank: Option<u64>,
    entry: &'a CatalogEntry,
    execution: &'a Execution,
    /// The parts that are committed already.
    committed: usize,
    /// The number of scripts in each transaction, or empty for a single one.
    transactions: &'a [usize],
}

impl<'a> From<&'a Step<'_>> for Body<'a> {
    fn from(step: &'a Step<'_>) -> Self {
        Self {
            rank: None,
            entry: step.entry,
            execution: &step.execution,
            committed: step.committed,
            transactions: &step.transactions,
        }
    }
}

impl<'a> From<&'a Undo<'_>> for Body<'a> {
    fn from(undo: &'a Undo<'_>) -> Self {
        Self {
            rank: Some(undo.installation_rank),
            entry: undo.entry,
            execution: &undo.execution,
            committed: 0,
            transactions: &[],
        }
    }
}

impl Body<'_> {
    /// Its scripts, each transaction's under a heading if there are several.
    fn scripts(&self, out: &mut String, scripts: &[String]) {
        let mut rest = scripts;

        for (index, count) in self.transactions.iter().enumerate() {
            let (transaction, after) = rest.split_at((*count).min(rest.len()));

            line(
                out,
                3,
                format_args!(
                    "transaction {} of {}:",
                    self.committed + index + 1,
                    self.entry.parts()
                ),
            );
            texts(out, 4, transaction);
            rest = after;
        }

        texts(out, 3, rest);
    }
}

fn texts(out: &mut String, depth: usize, scripts: &[String]) {
    for text in scripts.iter().flat_map(|script| script.trim().lines()) {
        line(out, depth, format_args!("{text}"));
    }
}

pub(super) fn steps<'a>(out: &mut String, label: &str, steps: impl Iterator<Item = Body<'a>>) {
    let mut steps = steps.peekable();

    if steps.peek().is_none() {
        line(out, 1, format_args!("{label}: nothing"));

        return;
    }

    line(out, 1, format_args!("{label}:"));

    for body in steps {
        let rank = body
            .rank
            .map(|rank| format!("#{rank} "))
            .unwrap_or_default();

        line(out, 2, format_args!("{rank}{}", self::entry(body.entry)));

        if matches!(body.execution, Execution::Partial(_)) {
            line(
                out,
                3,
                format_args!("(in part: apply puts the rest of the column's definition for `...`)"),
            );
        }

        match body.execution {
            Execution::Static(scripts) | Execution::Partial(scripts) => body.scripts(out, scripts),
            Execution::Opaque => line(out, 3, format_args!("(imperative Rust body)")),
        }
    }
}

pub(super) fn blockers(out: &mut String, blockers: &[Blocker]) {
    if blockers.is_empty() {
        return;
    }

    line(out, 1, format_args!("blocked by:"));

    for blocker in blockers {
        line(out, 2, format_args!("{}", describe(blocker)));
    }
}

/// One line saying what `blocker` refuses and why.
pub(in crate::commands) fn describe(blocker: &Blocker) -> String {
    match blocker {
        Blocker::Unmanaged => "the target has user objects but no journal: adopt it".into(),
        Blocker::Stream { stream, scheme } => {
            format!("the journal belongs to stream {stream} ({scheme})")
        }
        Blocker::Locked => "another runner holds the target's lock".into(),
        Blocker::Claimed => {
            "SQLite's owner claim is set: release it once its runner has stopped".into()
        }
        Blocker::Interrupted(attempt) => format!(
            "interrupted {}; apply records it rolled back",
            self::attempt(attempt)
        ),
        Blocker::Unresolved(attempt) => format!(
            "unresolved {}; its effects may persist: recover it",
            self::attempt(attempt)
        ),
        Blocker::Unfinished(left) => format!(
            "{} is unfinished ({} parts committed): finish it with apply, or recover attempt {}",
            left.version, left.parts, left.attempt
        ),
        Blocker::Missing { version, checksum } => format!(
            "{version} ({}) is recorded but missing from the catalog",
            short(checksum)
        ),
        Blocker::Changed {
            version,
            installed,
            catalog,
        } => format!(
            "{version} changed since it ran: recorded {}, catalog {}",
            short(installed),
            short(catalog)
        ),
        Blocker::Duplicate(version) => format!("{version} is recorded more than once"),
        Blocker::Late { version, .. } => {
            format!("{version} is pending below an installed version (late)")
        }
        Blocker::Uncovered { version, boundary } => {
            format!("{version} is at or below the coverage boundary {boundary} but not covered")
        }
        Blocker::Irreversible(version) => format!("{version} has no down body"),
        Blocker::Interleaved(version) => {
            format!("{version} stays installed among the installations to undo")
        }
        Blocker::Exceeds {
            requested,
            installed,
        } => format!("{requested} installations requested, {installed} installed"),
        Blocker::Boundary {
            requested,
            boundary,
        } => format!("{requested} is below the coverage boundary {boundary}"),
    }
}
