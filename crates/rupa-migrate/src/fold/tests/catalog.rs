//! The catalog check: each row of its table, after a snapshot and on the
//! way back, and what it lets through.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::dialect::DialectId;
use rupa_core::schema::{TypeKind, TypeRef};

use super::*;
use crate::{
    Catalog, Metadata, MigrationInfo, MigrationKind, Planned, PlannedMigration, Policy,
    ValidationError, Version, VersionScheme, Warning,
};

/// A planned migration from functions.
struct Step {
    metadata: &'static Metadata,
    up: fn() -> Plan,
    down: Option<fn() -> Plan>,
}

impl MigrationInfo for Step {
    fn info(&self) -> &'static Metadata {
        self.metadata
    }
}

impl PlannedMigration for Step {
    fn plan(&self) -> Plan {
        (self.up)()
    }

    fn down(&self) -> Option<Plan> {
        self.down.map(|down| down())
    }
}

/// Incremental `version` running `up`, undone by `down`.
fn up(version: &'static str, up: fn() -> Plan, down: Option<fn() -> Plan>) -> Planned<Step> {
    step(version, MigrationKind::Incremental, up, down)
}

/// A snapshot at `version` that creates what `up` does.
fn snapshot(version: &'static str, up: fn() -> Plan) -> Planned<Step> {
    step(version, MigrationKind::Snapshot, up, None)
}

fn step(
    version: &'static str,
    kind: MigrationKind,
    up: fn() -> Plan,
    down: Option<fn() -> Plan>,
) -> Planned<Step> {
    let metadata = Box::leak(Box::new(Metadata {
        version,
        description: "fixture",
        policy: Policy::TransactionalRequired,
        kind,
        inputs: &[],
    }));

    Planned(Step { metadata, up, down })
}

fn catalog(steps: &[Planned<Step>]) -> Catalog<'_, Planned<Step>> {
    Catalog::new("primary", VersionScheme::Numbered, steps).expect("valid catalog")
}

/// The catalog check of `steps` on `dialect`, as `apply`, `plan` and
/// `validate` run it before they touch a target.
fn check(steps: &[Planned<Step>], dialect: DialectId) -> Result<(), ValidationError> {
    catalog(steps).check(dialect, &[Policy::TransactionalRequired])
}

/// The conflict the check reports on every engine, as text.
fn conflict(steps: &[Planned<Step>]) -> String {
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

#[test]
fn a_used_type_is_refused_on_postgres_only() {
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
