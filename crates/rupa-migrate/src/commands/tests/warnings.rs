//! Warnings in the human and JSON output of every command that reports them.

use rupa_core::DialectId;
use rupa_core::schema::TypeRef;
use serde_json::Value;

use super::*;
use crate::{
    ApplyPlan, ApplyReport, DatabaseObject, Exclusion, Execution, Inspection, Journal, ObjectKind,
    RevertPlan, RevertReport, SchemaObject, Status, Step, Warning,
};

/// What every outcome below warns of.
fn warning() -> Warning {
    Warning::NoCompositeTypes {
        version: version("2"),
        dialect: DialectId::MySql,
        ty: TypeRef::named("point").in_schema("geo"),
    }
}

/// The status of a fresh MySQL target.
fn fresh<'c, M>(catalog: &'c Catalog<'_, M>) -> Status<'c> {
    catalog.classify(
        Inspection {
            exclusion: Exclusion::Free,
            journal: Journal::Fresh,
        },
        DialectId::MySql,
    )
}

#[test]
fn warnings_are_shown_for_validate_plan_apply_and_reverts_alike() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let warnings = vec![warning()];
    let outcomes = [
        Outcome::new("validate", &numbered).report(Report::Validated {
            engine: Some(Engine::MySql),
            warnings: warnings.clone(),
        }),
        Outcome::new("plan", &numbered).report(Report::Plan(ApplyPlan {
            status: fresh(&numbered),
            steps: Vec::new(),
            covered: Vec::new(),
            late: Vec::new(),
            warnings: warnings.clone(),
        })),
        Outcome::new("apply", &numbered).report(Report::Applied(ApplyReport {
            applied: vec![version("2")],
            warnings: warnings.clone(),
            ..ApplyReport::default()
        })),
        Outcome::new("revert-plan", &numbered).report(Report::RevertPlan(RevertPlan {
            status: fresh(&numbered),
            steps: Vec::new(),
            remaining: Vec::new(),
            warnings: warnings.clone(),
        })),
        Outcome::new("revert", &numbered).report(Report::Reverted(RevertReport {
            reverted: vec![version("2")],
            warnings,
            ..RevertReport::default()
        })),
    ];

    for outcome in outcomes {
        let human = outcome.render(Format::Human, &Redactor::new());
        let json: Value = serde_json::from_str(&outcome.render(Format::Json, &Redactor::new()))
            .expect("one JSON document");

        assert_eq!(outcome.warnings(), [warning()], "{}", outcome.command);
        assert_eq!(outcome.exit(), Exit::Success, "a warning blocks nothing");
        assert!(
            human.contains(
                "warning: migration 2: mysql has no composite types, so the step on type `geo.point` runs nothing"
            ),
            "{human}"
        );
        assert_eq!(json["warnings"][0]["kind"], "no-composite-types", "{json}");
        assert_eq!(json["warnings"][0]["version"], "2");
        assert_eq!(json["warnings"][0]["dialect"], "mysql");
        assert_eq!(json["warnings"][0]["type"]["schema"], "geo");
        assert_eq!(json["warnings"][0]["type"]["name"], "point");
    }
}

#[test]
fn an_enum_whose_columns_a_step_may_miss_is_shown() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let outcome = Outcome::new("apply", &numbered).report(Report::Applied(ApplyReport {
        applied: vec![version("2")],
        warnings: vec![Warning::UnknownEnumColumns {
            version: version("2"),
            dialect: DialectId::Sqlite,
            ty: TypeRef::named("status"),
        }],
        ..ApplyReport::default()
    }));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json: Value = serde_json::from_str(&outcome.render(Format::Json, &Redactor::new()))
        .expect("one JSON document");

    assert!(
        human.contains("warning: migration 2: sqlite has no enum types, and the migrations before the step on enum `status` don't show every column of it, so it may leave one unchanged"),
        "{human}"
    );
    assert_eq!(
        json["warnings"][0]["kind"], "unknown-enum-columns",
        "{json}"
    );
    assert_eq!(json["warnings"][0]["dialect"], "sqlite");
    assert_eq!(json["warnings"][0]["type"]["name"], "status");
}

#[test]
fn a_step_shown_in_part_says_so() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let status = fresh(&numbered);
    let entry = status.pending[0];
    let outcome = Outcome::new("plan", &numbered).report(Report::Plan(ApplyPlan {
        status,
        steps: vec![Step {
            entry,
            execution: Execution::Partial(vec![
                "ALTER TABLE `t` MODIFY COLUMN `c` enum('a') ...".to_owned(),
            ]),
            committed: 0,
            transactions: Vec::new(),
        }],
        covered: Vec::new(),
        late: Vec::new(),
        warnings: Vec::new(),
    }));
    let human = outcome.render(Format::Human, &Redactor::new());
    let json: Value = serde_json::from_str(&outcome.render(Format::Json, &Redactor::new()))
        .expect("one JSON document");
    let execution = &json["report"]["steps"][0]["execution"];

    assert!(
        human.contains("(in part: apply puts the rest of the column's definition for `...`)"),
        "{human}"
    );
    assert_eq!(execution["kind"], "partial", "{json}");
    assert_eq!(
        execution["scripts"][0],
        "ALTER TABLE `t` MODIFY COLUMN `c` enum('a') ..."
    );
}

#[test]
fn a_name_no_migration_creates_is_shown_with_its_object() {
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let unknown = |object| Warning::UnknownName {
        version: version("2"),
        object,
    };
    let objects = [
        (
            SchemaObject::Table {
                schema: Some("geo".to_owned()),
                name: "maps".to_owned(),
            },
            "table `geo.maps`",
            serde_json::json!({ "kind": "table", "schema": "geo", "name": "maps" }),
        ),
        (
            SchemaObject::Label {
                ty: "status".to_owned(),
                label: "lost".to_owned(),
            },
            "label `lost` of type `status`",
            serde_json::json!({ "kind": "label", "type": "status", "name": "lost" }),
        ),
        (
            SchemaObject::Object(Box::new(DatabaseObject::new(
                ObjectKind::MaterializedView,
                "totals",
            ))),
            "materialized view `totals`",
            serde_json::json!({
                "kind": "materialized-view",
                "schema": null,
                "name": "totals",
                "arguments": null,
                "table": null,
            }),
        ),
    ];

    for (object, shown, json_object) in objects {
        let outcome = Outcome::new("validate", &numbered).report(Report::Validated {
            engine: Some(Engine::MySql),
            warnings: vec![unknown(object)],
        });
        let human = outcome.render(Format::Human, &Redactor::new());
        let json: Value = serde_json::from_str(&outcome.render(Format::Json, &Redactor::new()))
            .expect("one JSON document");

        assert!(
            human.contains(&format!(
                "warning: migration 2: no earlier migration creates {shown}"
            )),
            "{human}"
        );
        assert_eq!(json["warnings"][0]["kind"], "unknown-name", "{json}");
        assert_eq!(json["warnings"][0]["version"], "2");
        assert_eq!(json["warnings"][0]["object"], json_object);
    }
}
