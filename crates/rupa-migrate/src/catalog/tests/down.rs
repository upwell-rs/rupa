use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType};

use super::plans::planless;
use super::*;

const NOTES: TableRef = TableRef::new("notes");

/// A migration that creates `notes`, undone by nothing.
fn created() -> Fixture {
    Fixture::new(planless(), || {
        Plan::new().sql("CREATE TABLE notes (id INTEGER)")
    })
}

/// The same migration, whose type says nothing of a down plan.
struct Upward;

impl MigrationInfo for Upward {
    fn info(&self) -> &'static Metadata {
        planless()
    }
}

impl PlannedMigration for Upward {
    fn plan(&self) -> Plan {
        created().plan()
    }
}

/// An imperative migration that declares a down body.
struct Declared(&'static Metadata);

impl MigrationInfo for Declared {
    fn info(&self) -> &'static Metadata {
        self.0
    }

    fn reversal(&self) -> Reversal {
        Reversal::Imperative
    }
}

#[test]
fn a_down_body_extends_the_checksum_and_its_absence_keeps_it() {
    let irreversible = digest(created().planned()).expect("irreversible");
    let without_down = digest(Planned(Upward)).expect("plan only");
    let dropped = digest(
        created()
            .down(|| Plan::new().sql("DROP TABLE notes"))
            .planned(),
    )
    .expect("down plan");
    let renamed = digest(
        created()
            .down(|| Plan::new().rename_table(NOTES, "old_notes"))
            .planned(),
    )
    .expect("another down plan");
    let imperative = digest(Entry(metadata("1", "fn up() {}"))).expect("imperative");
    let declared = digest(Declared(metadata("1", "fn up() {}"))).expect("declared");

    assert_eq!(
        irreversible, without_down,
        "an artifact without a down body keeps the checksum it always had"
    );
    assert_ne!(dropped, irreversible);
    assert_ne!(dropped, renamed, "the down plan is part of the identity");
    assert_ne!(imperative, declared, "declaring a down body is a change");
}

#[test]
fn an_empty_down_plan_is_rejected() {
    assert!(matches!(
        digest(created().down(Plan::new).planned()),
        Err(ValidationError::EmptyPlan(version)) if version == "1"
    ));
}

#[test]
fn down_plans_are_validated_for_the_session_dialect() {
    let migrations = [created()
        .down(|| Plan::new().add_column_to(NOTES, ColumnDef::new("slug", ColumnType::Text)))
        .planned()];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");

    assert!(
        catalog
            .check(DialectId::Postgres, &[Policy::TransactionalRequired])
            .is_ok()
    );
    assert!(
        matches!(
            catalog.check(DialectId::Sqlite, &[Policy::TransactionalRequired]),
            Err(ValidationError::Schema(_))
        ),
        "a down plan the dialect cannot render is refused before any target is touched"
    );
}
