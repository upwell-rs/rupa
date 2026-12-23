//! Reports of a migration only some parts of which are committed.

use rupa_core::DialectId;
use serde_json::{Value, json};

use super::*;
use crate::fixtures::{self, Fixture};
use crate::{
    ApplyOptions, ApplyReport, Blocker, Checksum, Exclusion, Inspection, Journal, Plan, Planned,
    Records, Unfinished,
};

fn parts() -> Plan {
    Plan::new()
        .sql("SELECT 1")
        .commit()
        .sql("SELECT 2")
        .commit()
        .sql("SELECT 3")
}

fn migrations() -> [Planned<Fixture>; 1] {
    [Fixture::new(fixtures::metadata("1", MigrationKind::Incremental), parts).planned()]
}

/// What `outcome` renders for people and for machines.
fn rendered(outcome: &Outcome<'_>) -> (String, Value) {
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = outcome.render(Format::Json, &Redactor::new());

    (
        human,
        serde_json::from_str(&json).expect("one JSON document"),
    )
}

#[test]
fn a_plan_shows_how_far_it_got_and_the_transactions_that_remain() {
    let migrations = migrations();
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let checksum = catalog
        .entries()
        .next()
        .expect("one entry")
        .checksum_for(DialectId::Postgres);
    let target = Inspection {
        exclusion: Exclusion::Free,
        journal: Journal::Managed(Records {
            stream: "primary".into(),
            scheme: "numbered".into(),
            history: Vec::new(),
            coverage: None,
            initialized: true,
            attempts: Vec::new(),
            unfinished: Some(Unfinished::new(4, "1".into(), checksum, 1)),
        }),
    };
    let plan = catalog
        .plan_for(
            catalog.classify(target, DialectId::Postgres),
            &ApplyOptions::DEFAULT,
        )
        .expect("renderable plan");
    let (human, json) = rendered(&Outcome::new("plan", &catalog).report(Report::Plan(plan)));

    assert!(
        human.contains("attempt 4, 1 of 3 parts committed; the next apply continues it\n"),
        "{human}"
    );
    assert!(
        human.contains(
            "      transaction 2 of 3:\n        SELECT 2\n      transaction 3 of 3:\n        SELECT 3\n"
        ),
        "{human}"
    );
    assert_eq!(
        json["report"]["status"]["unfinished"],
        json!({
            "attempt": 4,
            "version": "1",
            "checksum": checksum.to_string(),
            "parts": 1,
            "total": 3,
        })
    );
    assert_eq!(json["report"]["steps"][0]["committed"], 1);
    assert_eq!(json["report"]["steps"][0]["transactions"], json!([1, 1]));
}

#[test]
fn a_failed_apply_says_what_it_left_unfinished() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let left = Unfinished::new(4, "2".into(), Checksum::from_bytes([7; 32]), 2);
    let report = ApplyReport {
        unfinished: Some(left.clone()),
        ..ApplyReport::default()
    };
    let (human, json) = rendered(&Outcome::new("apply", &numbered).report(Report::Applied(report)));

    assert!(!human.contains("nothing to apply"), "{human}");
    assert!(
        human.contains("unfinished: 2 (070707070707), attempt 4, 2 parts committed"),
        "{human}"
    );
    assert_eq!(json["report"]["unfinished"]["parts"], 2);
    assert_eq!(json["report"]["unfinished"]["total"], Value::Null);
    assert_eq!(
        human::describe(&Blocker::Unfinished(left)),
        "2 is unfinished (2 parts committed): finish it with apply, or recover attempt 4"
    );
}

#[test]
fn a_blocker_names_the_unfinished_migration() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let checksum = Checksum::from_bytes([7; 32]);
    let target = Inspection {
        exclusion: Exclusion::Free,
        journal: Journal::Managed(Records {
            stream: "primary".into(),
            scheme: "numbered".into(),
            history: Vec::new(),
            coverage: None,
            initialized: true,
            attempts: Vec::new(),
            unfinished: Some(Unfinished::new(4, "9".into(), checksum, 2)),
        }),
    };
    let status = numbered.classify(target, DialectId::Postgres);
    let (_, json) = rendered(&Outcome::new("status", &numbered).report(Report::Status(status)));
    let blockers = json["report"]["blockers"].as_array().expect("blockers");

    assert!(
        blockers.contains(&json!({
            "kind": "unfinished",
            "message": "9 is unfinished (2 parts committed): finish it with apply, or recover attempt 4",
            "unfinished": {
                "attempt": 4,
                "version": "9",
                "checksum": checksum.to_string(),
                "parts": 2,
                "total": null,
            },
        })),
        "{blockers:?}"
    );
}
