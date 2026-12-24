//! Plans with commits: their identity, their parts and where they are refused.

use super::plans::{plan_digest, planless};
use super::*;

/// The number of transactions `plan` takes under `policy`.
fn parts(policy: Policy, plan: fn() -> Plan) -> usize {
    let metadata: &'static Metadata = Box::leak(Box::new(Metadata {
        policy,
        ..*planless()
    }));
    let migrations = [Fixture::new(metadata, plan).planned()];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid");

    catalog.entries[0].parts()
}

#[test]
fn a_commit_is_part_of_the_checksum_where_it_stands() {
    let digests = [
        plan_digest(|| Plan::new().sql("a").sql("b").sql("c")),
        plan_digest(|| Plan::new().sql("a").commit().sql("b").sql("c")),
        plan_digest(|| Plan::new().sql("a").sql("b").commit().sql("c")),
        plan_digest(|| Plan::new().sql("a").sql("b").sql("c").commit()),
    ];

    for (index, digest) in digests.iter().enumerate() {
        assert!(!digests[index + 1..].contains(digest), "{index}");
    }
}

#[test]
fn only_a_commit_between_operations_makes_another_part() {
    let cases: [(fn() -> Plan, usize); 6] = [
        (|| Plan::new().sql("a").sql("b"), 1),
        (|| Plan::new().commit().sql("a"), 1),
        (|| Plan::new().sql("a").commit(), 1),
        (|| Plan::new().sql("a").commit().sql("b"), 2),
        (|| Plan::new().sql("a").commit().commit().sql("b"), 2),
        (
            || Plan::new().sql("a").commit().sql("b").commit().sql("c"),
            3,
        ),
    ];

    for (index, (plan, expected)) in cases.into_iter().enumerate() {
        assert_eq!(
            parts(Policy::TransactionalRequired, plan),
            expected,
            "case {index}"
        );
        assert_eq!(parts(Policy::NonTransactional, plan), 1, "case {index}");
    }
}

#[test]
fn a_plan_of_commits_is_empty() {
    let refused = digest(Fixture::new(planless(), || Plan::new().commit().commit()).planned());

    assert!(matches!(refused, Err(ValidationError::EmptyPlan(version)) if version == "1"));
}

#[test]
fn a_down_plan_and_a_snapshot_cant_commit() {
    let up = || Plan::new().sql("a").commit().sql("b");
    let down = digest(Fixture::new(planless(), up).down(up).planned());
    let snapshot =
        digest(Fixture::new(crate::fixtures::metadata("1", MigrationKind::Snapshot), up).planned());

    assert!(
        matches!(down, Err(ValidationError::DownCommit(version)) if version.to_string() == "1")
    );
    assert!(matches!(
        snapshot,
        Err(ValidationError::SnapshotCommit(version)) if version.to_string() == "1"
    ));
}
