//! The catalog check: each row of its table, after a snapshot and on the
//! way back, and what it lets through.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::dialect::DialectId;
use rupa_core::schema::{TypeKind, TypeRef};

use super::*;
use crate::fixtures::{Fixture, metadata};
use crate::{
    Catalog, MigrationKind, Planned, Policy, ValidationError, Version, VersionScheme, Warning,
};

/// Incremental `version` running `up`, undone by `down`.
fn up(version: &'static str, up: fn() -> Plan, down: Option<fn() -> Plan>) -> Planned<Fixture> {
    let step = Fixture::new(metadata(version, MigrationKind::Incremental), up);

    match down {
        Some(down) => step.down(down).planned(),
        None => step.planned(),
    }
}

/// A snapshot at `version` that creates what `up` does.
fn snapshot(version: &'static str, up: fn() -> Plan) -> Planned<Fixture> {
    Fixture::new(metadata(version, MigrationKind::Snapshot), up).planned()
}

fn catalog(steps: &[Planned<Fixture>]) -> Catalog<'_, Planned<Fixture>> {
    Catalog::new("primary", VersionScheme::Numbered, steps).expect("valid catalog")
}

/// The catalog check of `steps` on `dialect`, as `apply`, `plan` and
/// `validate` run it before they touch a target.
fn check(steps: &[Planned<Fixture>], dialect: DialectId) -> Result<(), ValidationError> {
    catalog(steps).check(dialect, &[Policy::TransactionalRequired])
}

/// The conflict the check reports on every engine, as text.
fn conflict(steps: &[Planned<Fixture>]) -> String {
    let refusals: Vec<String> = [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite]
        .into_iter()
        .map(|dialect| match check(steps, dialect) {
            Err(ValidationError::Conflict(conflict)) => conflict.to_string(),
            other => panic!("{dialect:?}: a conflict: {other:?}"),
        })
        .collect();

    assert!(
        refusals.windows(2).all(|pair| pair[0] == pair[1]),
        "{refusals:?}"
    );

    refusals[0].clone()
}

fn version(value: &str) -> Version {
    VersionScheme::Numbered.parse(value).expect("a version")
}

#[test]
fn using_what_an_earlier_migration_dropped_names_both() {
    let steps = [
        up("1", both, None),
        up("2", || Plan::new().drop_table(NOTES), None),
        up("3", || Plan::new().drop_column(NOTES, "title"), None),
    ];

    assert_eq!(
        conflict(&steps),
        "migration 3, step 1: table `notes` was dropped by migration 2"
    );
}

#[test]
fn creating_what_exists_names_both() {
    let steps = [
        up("1", both, None),
        up(
            "2",
            || {
                Plan::new()
                    .create_index(notes_index("notes_title", &["title"]))
                    .create_index(notes_index("notes_title", &["id"]))
            },
            None,
        ),
    ];

    assert_eq!(
        conflict(&steps),
        "migration 2, step 2: index `notes_title` of table `notes` exists already, created by migration 2"
    );
}

#[test]
fn a_name_no_migration_created_warns_and_passes() {
    let steps = [up(
        "1",
        || {
            Plan::new()
                .drop_table(TableRef::new("legacy"))
                .drop_table(TableRef::new("legacy"))
        },
        None,
    )];
    let catalog = catalog(&steps);

    assert!(check(&steps, DialectId::Postgres).is_ok());
    assert_eq!(
        catalog.warnings(Engine::Postgres),
        [Warning::UnknownName {
            version: version("1"),
            object: table_object("legacy"),
        }],
        "once per migration and name, and never refused"
    );
}

#[test]
fn a_sql_step_makes_what_it_may_change_uncertain() {
    let steps = [
        up("1", both, None),
        up(
            "2",
            || {
                Plan::new()
                    .drop_table(NOTES)
                    .sql("CREATE TABLE notes (id INTEGER)")
            },
            None,
        ),
        up(
            "3",
            || {
                Plan::new()
                    .drop_column(NOTES, "id")
                    .drop_table(TableRef::new("legacy"))
            },
            None,
        ),
    ];

    assert!(check(&steps, DialectId::Postgres).is_ok());
    assert_eq!(
        catalog(&steps).warnings(Engine::Postgres),
        [],
        "nothing is certainly unknown"
    );
}

#[test]
fn a_snapshot_starts_anew_with_what_it_creates() {
    let steps = [
        up("1", || Plan::new().create_table(authors()), None),
        up("2", || Plan::new().drop_table(AUTHORS), None),
        snapshot("2", || Plan::new().create_table(authors())),
        up("3", || Plan::new().create_table(authors()), None),
    ];

    assert_eq!(
        conflict(&steps),
        "migration 3, step 1: table `authors` exists already, created by migration 2"
    );
}

#[test]
fn a_down_plan_follows_what_the_later_migrations_leave() {
    let steps = [
        up(
            "1",
            both,
            Some(|| Plan::new().drop_table(NOTES).drop_table(AUTHORS)),
        ),
        up(
            "2",
            || Plan::new().rename_table(NOTES, "entries"),
            Some(|| Plan::new().drop_column(TableRef::new("entries"), "title")),
        ),
    ];

    assert_eq!(
        conflict(&steps),
        "the down plan of migration 1, step 1: table `notes` was renamed to `entries` by migration 2"
    );
}

#[test]
fn an_irreversible_migration_ends_the_way_back() {
    let steps = [
        up("1", both, Some(|| Plan::new().drop_table(NOTES))),
        up("2", || Plan::new().drop_table(NOTES), None),
    ];

    assert!(check(&steps, DialectId::Sqlite).is_ok());
}

/// The names `steps` use that no migration creates, by version.
fn unknown(steps: &[Planned<Fixture>]) -> Vec<(String, String)> {
    catalog(steps)
        .warnings(Engine::Postgres)
        .into_iter()
        .map(|warning| match warning {
            Warning::UnknownName { version, object } => (version.to_string(), object.to_string()),
            other => panic!("an unknown name: {other}"),
        })
        .collect()
}

fn drop_legacy() -> Plan {
    Plan::new().drop_table(TableRef::new("legacy"))
}

#[test]
fn a_down_plan_below_an_irreversible_migration_is_checked() {
    let steps = [
        up(
            "1",
            both,
            Some(|| Plan::new().drop_table(NOTES).drop_column(NOTES, "title")),
        ),
        up(
            "2",
            || Plan::new().create_index(notes_index("n", &["id"])),
            None,
        ),
    ];

    assert_eq!(
        conflict(&steps),
        "the down plan of migration 1, step 2: table `notes` was dropped by the down plan of migration 1",
        "a target at version 1 can still go back"
    );
}

#[test]
fn a_down_plan_is_checked_from_every_version_a_target_can_be_at() {
    fn comment() -> Plan {
        Plan::new().comment_table(NOTES, None)
    }

    let steps = [
        up("1", both, Some(|| Plan::new().drop_column(NOTES, "title"))),
        up(
            "2",
            || Plan::new().drop_column(NOTES, "title"),
            Some(comment),
        ),
        up(
            "3",
            || {
                Plan::new()
                    .add_column_to(NOTES, ColumnDef::new("title", ColumnType::Text).nullable())
            },
            Some(comment),
        ),
    ];

    assert_eq!(
        conflict(&steps),
        "the down plan of migration 1, step 1: column `title` of table `notes` was dropped by migration 2",
        "going back from version 2 fails, though going back from 3 works"
    );
}

#[test]
fn a_snapshot_stands_for_incrementals_that_were_removed() {
    let steps = [
        up("5", || Plan::new().drop_column(NOTES, "body"), None),
        snapshot("5", both),
        up(
            "6",
            || {
                Plan::new()
                    .rename_column(NOTES, "title", "heading")
                    .drop_table(TableRef::new("legacy"))
            },
            Some(|| Plan::new().rename_column(NOTES, "heading", "title")),
        ),
    ];

    assert_eq!(
        unknown(&steps),
        [("6".to_owned(), "table `legacy`".to_owned())],
        "only a name the snapshot doesn't make either"
    );
    assert!(check(&steps, DialectId::Postgres).is_ok());
}

#[test]
fn an_unknown_name_is_listed_once_however_many_ways_lead_to_it() {
    let steps = [
        up("1", both, None),
        snapshot("1", both),
        up("2", drop_legacy, Some(drop_legacy)),
        up("3", || Plan::new().drop_table(TableRef::new("older")), None),
    ];

    assert_eq!(
        unknown(&steps),
        [
            ("2".to_owned(), "table `legacy`".to_owned()),
            ("3".to_owned(), "table `older`".to_owned())
        ]
    );
}

#[test]
fn unknown_names_are_listed_in_order_and_once_beside_a_conflict() {
    let steps = [
        up(
            "1",
            both,
            Some(|| Plan::new().drop_table(NOTES).drop_table(NOTES)),
        ),
        up("2", drop_legacy, Some(drop_legacy)),
        up(
            "3",
            || Plan::new().drop_table(TableRef::new("older")),
            Some(|| Plan::new().drop_table(TableRef::new("oldest"))),
        ),
    ];
    let names = [("2", "legacy"), ("3", "older"), ("3", "oldest")]
        .map(|(version, name)| (version.to_owned(), format!("table `{name}`")));

    assert!(check(&steps, DialectId::Postgres).is_err());
    assert_eq!(unknown(&steps), names);
}

#[test]
fn validate_reports_a_conflict() {
    let steps = [
        up("1", both, None),
        up("2", || Plan::new().create_table(notes()), None),
    ];
    let steps = catalog(&steps);

    for engine in [Engine::Postgres, Engine::Sqlite] {
        match steps.validate(engine) {
            Err(ValidationError::Conflict(conflict)) => {
                assert_eq!(
                    conflict.migration,
                    PlanSource::Up(version("2")),
                    "{engine:?}"
                );
            }
            other => panic!("{engine:?}: a conflict: {other:?}"),
        }
    }
}

#[test]
fn an_index_dropped_under_another_table_is_gone() {
    let steps = [
        up(
            "1",
            || both().create_index(notes_index("notes_ids", &["id"])),
            None,
        ),
        up("2", || Plan::new().drop_index(AUTHORS, "notes_ids"), None),
        up("3", || Plan::new().drop_index(NOTES, "notes_ids"), None),
    ];

    for dialect in [DialectId::Postgres, DialectId::Sqlite] {
        let refused = check(&steps, dialect).expect_err("the index is gone");

        assert_eq!(
            refused.to_string(),
            "migration 3, step 1: index `notes_ids` of table `notes` was dropped by migration 2"
        );
    }
}

#[test]
fn a_used_type_is_refused() {
    static STATUS: CustomType =
        CustomType::enumeration(&["new"]).named(TypeName::new(None, "status", r#""status""#));

    let steps = [
        up(
            "1",
            || {
                Plan::new().create_type(&STATUS).create_table(
                    Table::named("orders")
                        .column(ColumnDef::new("status", ColumnType::Custom(&STATUS))),
                )
            },
            None,
        ),
        up(
            "2",
            || Plan::new().drop_type(TypeRef::named("status"), TypeKind::Enum),
            None,
        ),
    ];

    assert!(matches!(
        check(&steps, DialectId::Postgres),
        Err(ValidationError::Conflict(conflict)) if matches!(*conflict.kind, FoldErrorKind::InUse { .. })
    ));
}

#[test]
fn a_key_the_engine_names_is_in_no_ones_way() {
    let steps = [
        up("1", both, None),
        up(
            "2",
            || Plan::new().add_constraint(AUTHORS, super::check("authors_name_key")),
            None,
        ),
    ];

    assert!(
        check(&steps, DialectId::Postgres).is_ok(),
        "a relation no migration made may have pushed the key to another name"
    );
}
