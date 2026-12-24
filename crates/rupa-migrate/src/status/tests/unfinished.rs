//! Tests of a migration only some parts of which are committed.

use super::*;
use crate::fixtures::{self, Fixture};
use crate::{RevertTarget, Unfinished};

type Entries = [Planned<Fixture>; 4];

/// The attempt at the unfinished migration.
const ATTEMPT: i64 = 7;

fn one() -> Plan {
    Plan::new().sql("one")
}

/// Three parts, the middle one of two scripts.
fn parts() -> Plan {
    Plan::new()
        .sql("a")
        .commit()
        .sql("b")
        .sql("c")
        .commit()
        .sql("d")
}

fn entry(version: &'static str, plan: fn() -> Plan) -> Planned<Fixture> {
    Fixture::new(
        fixtures::metadata(version, MigrationKind::Incremental),
        plan,
    )
    .down(one)
    .planned()
}

/// Incrementals `1` to `4`, of which `2` is in parts.
fn entries() -> Entries {
    [
        entry("1", one),
        entry("2", parts),
        entry("3", one),
        entry("4", one),
    ]
}

fn catalog(entries: &[Planned<Fixture>]) -> Catalog<'_, Planned<Fixture>> {
    Catalog::new("primary", VersionScheme::Numbered, entries).expect("valid catalog")
}

/// What `entries` record of a target that holds `installed` and `committed`
/// parts of `2`, whose last attempt is still journaled as running if
/// `interrupted`.
fn target(installed: &[&str], committed: usize, interrupted: bool) -> Inspection {
    let entries = entries();
    let original = catalog(&entries);
    let checksum = |text: &str| {
        original
            .entries()
            .find(|entry| entry.version == version(text))
            .map(|entry| entry.checksum_for(DialectId::Postgres))
            .expect("a catalog entry")
    };
    let history = installed
        .iter()
        .zip(1..)
        .map(|(version, installation_rank)| HistoryEntry {
            installation_rank,
            version: (*version).into(),
            checksum: checksum(version),
            provenance: Provenance::Executed,
        })
        .collect();
    let running = Attempt {
        checksum: checksum("2"),
        ..attempt(ATTEMPT, Policy::TransactionalRequired)
    };

    inspection(
        Exclusion::Free,
        Journal::Managed(Records {
            stream: "primary".into(),
            scheme: "numbered".into(),
            initialized: !installed.is_empty(),
            history,
            coverage: None,
            attempts: interrupted.then_some(running).into_iter().collect(),
            unfinished: Some(Unfinished::new(
                ATTEMPT,
                "2".into(),
                checksum("2"),
                committed,
            )),
        }),
    )
}

fn planned<'c>(
    catalog: &'c Catalog<'_, Planned<Fixture>>,
    target: Inspection,
    options: &ApplyOptions,
) -> ApplyPlan<'c> {
    catalog
        .plan_for(catalog.classify(target, DialectId::Postgres), options)
        .expect("renderable plan")
}

fn order(plan: &ApplyPlan<'_>) -> Vec<Version> {
    plan.steps.iter().map(|step| step.entry.version).collect()
}

#[test]
fn a_plan_continues_after_the_committed_parts() {
    let entries = entries();
    let catalog = catalog(&entries);
    let cases: [(usize, &[&str], &[usize]); 3] = [
        (0, &["a", "b", "c", "d"], &[1, 2, 1]),
        (1, &["b", "c", "d"], &[2, 1]),
        (2, &["d"], &[1]),
    ];

    for (committed, scripts, transactions) in cases {
        for interrupted in [false, true] {
            let target = target(&["1"], committed, interrupted);
            let plan = planned(&catalog, target, &ApplyOptions::DEFAULT);
            let step = &plan.steps[0];
            let scripts: Vec<_> = scripts.iter().map(|sql| (*sql).to_owned()).collect();

            assert!(plan.status.blockers.is_empty(), "{:?}", plan.status);
            assert_eq!(plan.status.unfinished.is_some(), committed > 0);
            assert_eq!(order(&plan), ["2", "3", "4"].map(version));
            assert_eq!(step.committed, committed);
            assert_eq!(step.transactions, transactions);
            assert_eq!(step.execution, Execution::Static(scripts));
            assert!(plan.steps[1].transactions.is_empty());
        }
    }
}

#[test]
fn an_unfinished_late_migration_runs_first() {
    let entries = entries();
    let catalog = catalog(&entries);
    let strict = planned(&catalog, target(&["3"], 1, false), &ApplyOptions::DEFAULT);
    let late = planned(
        &catalog,
        target(&["3"], 1, false),
        &ApplyOptions::new().order(Order::AllowLate),
    );

    assert!(matches!(
        strict.status.blockers.as_slice(),
        [Blocker::Late { version: blocked, .. }] if *blocked == version("1")
    ));
    assert!(late.status.blockers.is_empty(), "{:?}", late.status);
    assert_eq!(order(&late), ["2", "1", "4"].map(version));
    assert_eq!(late.late.len(), 2);
}

#[test]
fn an_apply_through_a_version_below_it_is_refused() {
    let entries = entries();
    let catalog = catalog(&entries);
    let refused = planned(
        &catalog,
        target(&["1"], 1, false),
        &ApplyOptions::new().through(version("1")),
    );
    let within = planned(
        &catalog,
        target(&["1"], 1, false),
        &ApplyOptions::new().through(version("2")),
    );

    assert!(matches!(
        refused.status.blockers.as_slice(),
        [Blocker::Unfinished(left)] if left.attempt == ATTEMPT
    ));
    assert!(within.status.blockers.is_empty());
    assert_eq!(order(&within), [version("2")]);
}

#[test]
fn a_changed_or_missing_unfinished_migration_blocks() {
    let changed = [entry("1", one), entry("2", one)];
    let missing = [entry("1", one), entry("3", one)];

    for (entries, is_changed) in [(changed, true), (missing, false)] {
        let catalog = catalog(&entries);
        let status = catalog.classify(target(&["1"], 1, false), DialectId::Postgres);

        assert!(
            matches!(
                (&status.blockers[..], is_changed),
                ([Blocker::Changed { .. }, Blocker::Unfinished(_)], true)
                    | ([Blocker::Missing { .. }, Blocker::Unfinished(_)], false)
            ),
            "{:?}",
            status.blockers
        );
    }
}

#[test]
fn a_revert_is_refused_only_once_a_part_is_committed() {
    let entries = entries();
    let catalog = catalog(&entries);

    for (committed, refused) in [(0, false), (1, true)] {
        let status = catalog.classify(target(&["1"], committed, false), DialectId::Postgres);
        let plan = catalog
            .revert_for(status, RevertTarget::Last(1))
            .expect("renderable revert plan");

        assert_eq!(
            matches!(plan.status.blockers[..], [Blocker::Unfinished(_)]),
            refused,
            "{:?}",
            plan.status.blockers
        );
    }
}

#[test]
fn an_interrupted_migration_without_parts_still_blocks() {
    let entries = [entry("1", one), entry("2", one)];
    let catalog = catalog(&entries);
    let status = catalog.classify(target(&["1"], 0, true), DialectId::Postgres);

    assert!(matches!(
        status.blockers.as_slice(),
        [Blocker::Interrupted(_)]
    ));
}

#[test]
fn an_unfinished_first_migration_does_not_start_from_a_snapshot() {
    let snapshot = Fixture::new(fixtures::metadata("3", MigrationKind::Snapshot), one).planned();
    let entries = [entry("2", parts), entry("3", one), snapshot];
    let catalog = catalog(&entries);
    let fresh = planned(&catalog, target(&[], 0, false), &ApplyOptions::DEFAULT);
    let left = planned(&catalog, target(&[], 1, false), &ApplyOptions::DEFAULT);

    assert_eq!(order(&fresh), [version("3")]);
    assert_eq!(fresh.covered, ["2", "3"].map(version));
    assert_eq!(order(&left), ["2", "3"].map(version));
    assert!(left.covered.is_empty());
}

/// The attempt ran outside a transaction, before the migration was rewritten
/// in parts.
#[test]
fn an_unresolved_attempt_blocks_a_migration_that_has_parts_now() {
    let entries = entries();
    let catalog = catalog(&entries);
    let mut target = target(&["1"], 0, true);

    if let Journal::Managed(records) = &mut target.journal {
        records.attempts[0].policy = Policy::NonTransactional;
    }

    let status = catalog.classify(target, DialectId::Postgres);

    assert!(
        matches!(&status.blockers[..], [Blocker::Unresolved(left)] if left.id == ATTEMPT),
        "{:?}",
        status.blockers
    );
}

/// The committed parts are of the plan that ran, not of the one that took its
/// place.
#[test]
fn a_changed_plan_is_shown_from_its_first_part() {
    fn changed() -> Plan {
        Plan::new().sql("x").commit().sql("y")
    }

    let entries = [entry("1", one), entry("2", changed)];
    let catalog = catalog(&entries);
    let plan = planned(&catalog, target(&["1"], 1, false), &ApplyOptions::DEFAULT);
    let step = &plan.steps[0];

    assert_eq!((step.committed, &step.transactions[..]), (0, &[1, 1][..]));
    assert_eq!(
        step.execution,
        Execution::Static(vec!["x".into(), "y".into()])
    );
}
