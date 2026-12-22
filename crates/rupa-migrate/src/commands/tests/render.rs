use std::io;

use rupa_core::DialectId;
use serde_json::Value;

use super::*;
use crate::{
    AdoptReport, ApplyReport, Checksum, Error, Exclusion, HistoryEntry, Inspection, Journal,
    Provenance, Records, RunError,
};

/// A connection string whose password a driver error might echo.
const URL: &str = "postgres://app:s3cret@db/app";

fn json(outcome: &Outcome<'_>, redactor: &Redactor) -> Value {
    serde_json::from_str(&outcome.render(Format::Json, redactor)).expect("one JSON document")
}

#[test]
fn exit_codes_are_stable() {
    let exits = [
        Exit::Success,
        Exit::Failed,
        Exit::Usage,
        Exit::Blocked,
        Exit::Busy,
        Exit::Uncertain,
        Exit::Reconciled,
        Exit::Migration,
    ];

    assert_eq!(exits.map(Exit::code), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(Exit::of(&Error::<io::Error>::Busy), Exit::Busy);
    assert_eq!(Exit::of(&Error::<io::Error>::Uncertain(7)), Exit::Uncertain);
    assert_eq!(
        Exit::of(&Error::<io::Error>::Reconciled(vec![7])),
        Exit::Reconciled
    );
    assert_eq!(Exit::of(&Error::<io::Error>::Unmanaged), Exit::Blocked);
    assert_eq!(
        Exit::of(&Error::<io::Error>::MissingDown(version("1"))),
        Exit::Migration
    );
    assert_eq!(
        Exit::of(&Error::Database(io::Error::other("lost"))),
        Exit::Failed
    );
}

#[test]
fn a_fresh_status_lists_pending_work_with_its_sources() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let status = numbered.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Fresh,
        },
        DialectId::Postgres,
    );
    let outcome = Outcome::new("status", &numbered).report(Report::Status(status));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());

    assert_eq!(outcome.exit(), Exit::Success, "pending work blocks nothing");
    assert!(
        human.starts_with("status: stream primary (numbered)\n"),
        "{human}"
    );
    assert!(
        human.contains("  target: fresh, never initialized, exclusion free\n"),
        "{human}"
    );
    assert!(
        human.contains("    1 (transactional) [0001_create_notes.sql]\n"),
        "{human}"
    );
    assert!(human.ends_with("result: success (exit 0)\n"), "{human}");
    assert_eq!(json["format"], REPORT_FORMAT);
    assert_eq!(json["exit"]["code"], 0);
    assert_eq!(json["report"]["dialect"], "postgresql");
    assert_eq!(json["report"]["classification"], "fresh");
    assert_eq!(json["report"]["pending"][1]["version"], "2");
    assert_eq!(json["report"]["pending"][1]["source"], "0002_add_slugs.sql");
    assert_eq!(json["report"]["pending"][1]["body_checksummed"], true);
    assert_eq!(json["failure"], Value::Null);
}

/// A scripted migration as rupa-build generates it: no inputs, and its
/// source path declared for reports only.
struct Scripted;

impl MigrationInfo for Scripted {
    fn info(&self) -> &'static Metadata {
        static BACKFILL: Metadata = Metadata {
            version: "2",
            description: "",
            policy: Policy::TransactionalRequired,
            kind: MigrationKind::Incremental,
            inputs: &[],
        };

        &BACKFILL
    }

    fn source(&self) -> Option<&'static str> {
        Some("0002_backfill.rs")
    }
}

#[test]
fn a_scripted_migration_shows_its_source_and_that_its_code_is_not_checksummed() {
    let entries = [Scripted];
    let scripted = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");
    let status = scripted.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Fresh,
        },
        DialectId::Postgres,
    );
    let outcome = Outcome::new("status", &scripted).report(Report::Status(status));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());
    let failed: Result<ApplyReport, RunError<io::Error, io::Error>> = Err(RunError::Migration {
        version: version("2"),
        source: io::Error::other("backfill failed"),
        report: Box::default(),
        cleanup: Vec::new(),
    });
    let failure = Outcome::new("apply", &scripted).ran(&scripted, failed, Report::Applied);
    let failure = self::json(&failure, &Redactor::new());

    assert!(
        human.contains("    2 (transactional) [0002_backfill.rs; code not checksummed]\n"),
        "{human}"
    );
    assert_eq!(json["report"]["pending"][0]["source"], "0002_backfill.rs");
    assert_eq!(json["report"]["pending"][0]["body_checksummed"], false);
    assert_eq!(failure["failure"]["source"], "0002_backfill.rs");
}

#[test]
fn a_status_with_blockers_exits_blocked_and_names_them() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let status = numbered.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Managed(Records {
                stream: "primary".into(),
                scheme: "numbered".into(),
                history: vec![HistoryEntry {
                    installation_rank: 1,
                    version: "3".into(),
                    checksum: Checksum::from_bytes([7; 32]),
                    provenance: Provenance::Executed,
                }],
                coverage: None,
                initialized: true,
                attempts: Vec::new(),
            }),
        },
        DialectId::Postgres,
    );
    let outcome = Outcome::new("status", &numbered).report(Report::Status(status));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());

    assert_eq!(outcome.exit(), Exit::Blocked);
    assert!(
        human.contains("    3 (070707070707) is recorded but missing from the catalog\n"),
        "{human}"
    );
    assert_eq!(
        json["exit"],
        serde_json::json!({ "code": 3, "status": "blocked" })
    );
    assert_eq!(json["report"]["blockers"][0]["kind"], "missing");
    assert_eq!(json["report"]["blockers"][0]["version"], "3");
}

#[test]
fn a_failed_body_reports_its_commits_source_and_causes_without_secrets() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let committed = ApplyReport {
        applied: vec![version("1")],
        ..ApplyReport::default()
    };
    let failed: Result<ApplyReport, RunError<io::Error, io::Error>> = Err(RunError::Migration {
        version: version("2"),
        source: io::Error::other(format!("server at {URL} refused: password s3cret")),
        report: Box::new(committed),
        cleanup: Vec::new(),
    });
    let outcome = Outcome::new("apply", &numbered).ran(&numbered, failed, Report::Applied);
    let redactor = Redactor::new().url(URL);
    let human = outcome.render(Format::Human, &redactor);
    let json = json(&outcome, &redactor);

    assert_eq!(outcome.exit(), Exit::Migration);
    assert!(human.contains("  applied: 1\n"), "{human}");
    assert!(
        human.contains("error: migration 2 failed: server at postgres://app:***@db/app"),
        "{human}"
    );
    assert!(human.contains("  source: 0002_add_slugs.sql\n"), "{human}");
    assert!(!human.contains("s3cret") && !json.to_string().contains("s3cret"));
    assert_eq!(json["report"]["applied"], serde_json::json!(["1"]));
    assert_eq!(json["failure"]["status"], "migration");
    assert_eq!(json["failure"]["migration"], "2");
    assert_eq!(json["failure"]["source"], "0002_add_slugs.sql");
}

#[test]
fn a_refused_run_carries_its_blockers_and_causes() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let refused: Result<ApplyReport, RunError<io::Error, io::Error>> =
        Err(RunError::Infrastructure {
            source: Error::Blocked(vec![crate::Blocker::Duplicate(version("1"))]),
            report: Box::default(),
            cleanup: vec![Error::Database(io::Error::other("release failed"))],
        });
    let outcome = Outcome::new("apply", &numbered).ran(&numbered, refused, Report::Applied);
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());

    assert_eq!(outcome.exit(), Exit::Blocked);
    assert!(
        human.contains("    1 is recorded more than once\n"),
        "{human}"
    );
    assert!(
        human.contains("  cleanup failed: migration database operation failed: release failed\n")
    );
    assert_eq!(json["failure"]["blockers"][0]["kind"], "duplicate");
    assert_eq!(json["failure"]["cleanup"].as_array().map(Vec::len), Some(1));
}

#[test]
fn assertions_say_that_nothing_verified_them() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let outcome = Outcome::new("adopt", &numbered).report(Report::Adopted {
        report: AdoptReport {
            adopted: vec![version("1"), version("2")],
        },
        through: version("2"),
        reason: "restored from backup".into(),
        evidence: Some("TICKET-7".into()),
    });
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());

    assert!(human.contains("nothing verified it"), "{human}");
    assert!(
        human.contains("  reason: restored from backup\n  evidence: TICKET-7\n"),
        "{human}"
    );
    assert_eq!(json["report"]["verified"], false);
    assert_eq!(json["report"]["adopted"], serde_json::json!(["1", "2"]));
}

#[test]
fn validating_every_engine_names_each_engine_it_is_invalid_for() {
    let entries = MIXED;
    let mixed = catalog(&entries);

    let every = Outcome::new("validate", &mixed).validate(&mixed, None);
    let postgres = Outcome::new("validate", &mixed).validate(&mixed, Some(Engine::Postgres));
    let mysql = Outcome::new("validate", &mixed).validate(&mixed, Some(Engine::MySql));
    let human = every.render(Format::Human, &Redactor::new());
    let json = json(&every, &Redactor::new());

    assert_eq!(every.exit(), Exit::Blocked);
    assert_eq!(postgres.exit(), Exit::Success);
    assert!(human.contains("invalid for: mysql, sqlite"), "{human}");
    assert!(
        human.contains("error: invalid for mysql: migration 1"),
        "{human}"
    );
    assert!(
        human.contains("also invalid for sqlite: migration 3"),
        "{human}"
    );
    assert_eq!(
        json["failure"]["engines"],
        serde_json::json!(["mysql", "sqlite"])
    );
    assert_eq!(
        mysql
            .failure
            .as_ref()
            .map(|failure| failure.engines.as_slice()),
        Some([Engine::MySql].as_slice())
    );
}

#[test]
fn a_plan_states_the_dialect_it_was_planned_for() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let status = numbered.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Fresh,
        },
        DialectId::Sqlite,
    );
    let plan = numbered
        .plan_for(status, &crate::ApplyOptions::DEFAULT)
        .expect("a plan");
    let outcome = Outcome::new("plan", &numbered).report(Report::Plan(plan));
    let json = json(&outcome, &Redactor::new());

    assert_eq!(json["report"]["status"]["dialect"], "sqlite");
    assert_eq!(json["report"]["steps"].as_array().map(Vec::len), Some(2));
}

#[test]
fn an_apply_report_shows_the_snapshot_its_coverage_and_the_actual_order() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let initialized = ApplyReport {
        snapshot: Some(version("1")),
        covered: vec![version("1")],
        applied: vec![version("2")],
        ..ApplyReport::default()
    };
    let late = ApplyReport {
        applied: vec![version("2"), version("1")],
        late: vec![version("1")],
        ..ApplyReport::default()
    };

    let initialized = Outcome::new("apply", &numbered).report(Report::Applied(initialized));
    let late = Outcome::new("apply", &numbered).report(Report::Applied(late));
    let initialized_human = initialized.render(Format::Human, &Redactor::new());
    let late_human = late.render(Format::Human, &Redactor::new());
    let initialized_json = json(&initialized, &Redactor::new());
    let late_json = json(&late, &Redactor::new());

    assert!(
        initialized_human.contains(
            "  initialized from snapshot 1\n  covered by the snapshot, not run: 1\n  applied: 2\n"
        ),
        "{initialized_human}"
    );
    assert_eq!(initialized_json["report"]["snapshot"], "1");
    assert_eq!(
        initialized_json["report"]["covered"],
        serde_json::json!(["1"])
    );
    assert!(
        late_human.contains("  applied: 2, 1\n  ran late, by permission: 1\n"),
        "the actual execution order, not version order: {late_human}"
    );
    assert_eq!(
        late_json["report"]["applied"],
        serde_json::json!(["2", "1"])
    );
    assert_eq!(late_json["report"]["late"], serde_json::json!(["1"]));
}

#[test]
fn a_status_shows_provenance_coverage_and_unresolved_attempts() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let checksum = |text: &str| {
        numbered
            .entries()
            .find(|entry| entry.version.to_string() == text)
            .map(|entry| entry.checksum_for(DialectId::Postgres))
            .expect("a catalog entry")
    };
    let records = Records {
        stream: "primary".into(),
        scheme: "numbered".into(),
        history: vec![HistoryEntry {
            installation_rank: 4,
            version: "2".into(),
            checksum: checksum("2"),
            provenance: Provenance::Recovered,
        }],
        coverage: Some(crate::Coverage {
            boundary: "1".into(),
            source: crate::CoverageSource::Adoption { id: 3 },
            members: vec![crate::CoverageMember {
                version: "1".into(),
                checksum: checksum("1"),
            }],
        }),
        initialized: true,
        attempts: vec![crate::Attempt {
            id: 7,
            version: "2".into(),
            checksum: checksum("2"),
            policy: Policy::NonTransactional,
            kind: MigrationKind::Incremental,
            direction: crate::Direction::Down { undoes: 4 },
        }],
    };
    let status = numbered.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Managed(records),
        },
        DialectId::Postgres,
    );

    let outcome = Outcome::new("status", &numbered).report(Report::Status(status));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = json(&outcome, &Redactor::new());

    assert_ne!(outcome.exit(), Exit::Success, "{human}");
    assert!(
        human.contains("  target: uncertain, initialized, exclusion free\n"),
        "{human}"
    );
    assert!(human.contains("    #4 2 recovered "), "{human}");
    assert!(
        human.contains("  covered by adoption through 1 (event 3): 1\n"),
        "{human}"
    );
    assert!(
        human
            .contains("  running attempts:\n    attempt 7: 2 down, undoing #4, nontransactional\n"),
        "{human}"
    );
    assert!(
        human.contains(
            "    unresolved attempt 7: 2 down, undoing #4, nontransactional; its effects may persist: recover it\n"
        ),
        "{human}"
    );
    assert_eq!(json["report"]["classification"], "uncertain");
    assert_eq!(json["report"]["history"][0]["provenance"], "recovered");
    assert_eq!(json["report"]["coverage"]["source"]["kind"], "adoption");
    assert_eq!(json["report"]["attempts"][0]["direction"]["undoes"], 4);
    assert_eq!(json["report"]["blockers"][0]["kind"], "unresolved");
    assert_eq!(json["report"]["blockers"][0]["attempt"]["id"], 7);
}

#[test]
fn recovery_reports_name_the_assertion_and_keep_its_audit() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let recovered = |action| {
        Outcome::new("recover", &numbered).report(Report::Recovered {
            action,
            reason: "checked the index by hand".into(),
            evidence: Some("TICKET-9".into()),
        })
    };

    let completed = recovered(crate::RecoveryAction::Completed(7));
    let restored = recovered(crate::RecoveryAction::Restored(8));
    let released = recovered(crate::RecoveryAction::ReleaseClaim);
    let completed_human = completed.render(Format::Human, &Redactor::new());
    let completed_json = json(&completed, &Redactor::new());

    assert!(
        completed_human.contains(
            "  asserted: attempt 7 completed: recorded as installed, provenance recovered; its body did not run again\n"
        ),
        "{completed_human}"
    );
    assert!(
        completed_human.contains(
            "  reason: checked the index by hand\n  evidence: TICKET-9\n  the journal keeps this assertion\n"
        ),
        "{completed_human}"
    );
    assert_eq!(
        completed_json["report"]["action"],
        serde_json::json!({ "kind": "completed", "attempt": 7 })
    );
    assert_eq!(completed_json["report"]["verified"], false);
    assert!(
        restored
            .render(Format::Human, &Redactor::new())
            .contains("attempt 8 was manually undone: abandoned")
    );
    assert_eq!(
        json(&released, &Redactor::new())["report"]["action"]["kind"],
        "release-claim"
    );
}

#[test]
fn warnings_are_shown_for_validate_plan_and_apply_alike() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let warning = crate::Warning::NoCompositeTypes {
        version: version("2"),
        dialect: DialectId::MySql,
        ty: rupa_core::schema::TypeRef::named("point").in_schema("geo"),
    };
    let applied = ApplyReport {
        applied: vec![version("2")],
        warnings: vec![warning],
        ..ApplyReport::default()
    };
    let outcomes = [
        Outcome::new("apply", &numbered).report(Report::Applied(applied)),
        Outcome::new("validate", &numbered).report(Report::Validated {
            engine: Some(Engine::MySql),
            warnings: vec![warning],
        }),
    ];

    for outcome in outcomes {
        let human = outcome.render(Format::Human, &Redactor::new());
        let json = json(&outcome, &Redactor::new());

        assert_eq!(outcome.warnings(), [warning]);
        assert_eq!(outcome.exit(), Exit::Success, "a warning blocks nothing");
        assert!(
            human.contains(
                "warning: migration 2: mysql has no composite types, so the step on type `geo.point` runs nothing"
            ),
            "{human}"
        );
        assert_eq!(json["warnings"][0]["kind"], "no-composite-types");
        assert_eq!(json["warnings"][0]["version"], "2");
        assert_eq!(json["warnings"][0]["dialect"], "mysql");
        assert_eq!(json["warnings"][0]["type"]["schema"], "geo");
        assert_eq!(json["warnings"][0]["type"]["name"], "point");
    }
}
