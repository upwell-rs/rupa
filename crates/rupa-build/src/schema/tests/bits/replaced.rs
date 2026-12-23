//! The bits of enums that take a dropped name, or that a snapshot, or another
//! catalog of the same database, declares too.

use rupa::core::ir::TableRef;
use rupa_migrate::SchemaEffect;
use rupa_migrate::schema::TypeKind;

use super::super::history::{Status, scripted};
use super::*;

static WATCHED_SET: CustomType = CustomType::set(Status::TYPE);

fn watch() -> Plan {
    Plan::new()
        .create_type(Status::TYPE)
        .create_table(seen("orders", &WATCHED_SET))
}

fn drop_status() -> Plan {
    Plan::new().drop_type(TypeRef::named("status"), TypeKind::Enum)
}

/// Makes `orders` again as a table of `set`, with the rows SQL saves.
fn made_again(set: &'static CustomType) -> Plan {
    Plan::new()
        .sql("CREATE TABLE copied (seen INTEGER NOT NULL)")
        .sql("INSERT INTO copied SELECT seen FROM orders")
        .drop_table(TableRef::new("orders"))
        .create_table(seen("orders", set))
        .sql("INSERT INTO orders SELECT seen FROM copied")
}

#[test]
fn an_enum_that_takes_a_dropped_name_does_not_read_its_sets_in_silence() {
    let moved = || drop_status().create_type(&LISTED);
    let kept = || drop_status().create_type(Said::TYPE);

    for error in both(
        &[planned(first(), watch), planned(second(), moved)],
        Engine::Postgres,
    ) {
        let error = error.expect_err("rows have other bits");

        assert!(
            matches!(error, Error::Schema(SchemaError::ContradictedBits { .. })),
            "{error}"
        );
    }

    for source in both(
        &[planned(first(), watch), planned(second(), kept)],
        Engine::Postgres,
    ) {
        let source = source.expect("the enum says the bits of the rows");

        assert!(
            source.contains("New = 2,") && source.contains("Open = 0,"),
            "{source}"
        );
    }
}

#[test]
fn an_enum_after_a_snapshot_tells_the_bits_nothing_before_it_does() {
    let later = || Plan::new().create_table(seen("shipped", &SAID_SET));

    assert_kept(&[
        scripted(first(), SchemaEffect::Analyzed),
        planned(second_snapshot(), listed),
        planned(third(), later),
    ]);
}

#[test]
fn a_snapshot_tells_the_order_where_all_it_covers_changes_no_type() {
    let steps = |effect| {
        [
            scripted(first(), effect),
            planned(second_snapshot(), listed),
        ]
    };

    for source in each(&steps(SchemaEffect::None)) {
        let source = source.expect("the order of the snapshot counts");

        assert!(
            source.contains("New = 0,") || source.contains("    New,"),
            "{source}"
        );
    }

    for error in each(&steps(SchemaEffect::Analyzed)) {
        let error = error.expect_err("the script may have added labels");

        assert!(
            matches!(error, Error::Schema(SchemaError::UntoldBits { .. })),
            "{error}"
        );
    }
}

/// PostgreSQL has one type of a name, so two catalogs declare one enum. A bit
/// both give a label of their own is not one of either.
#[test]
fn a_bit_two_catalogs_give_different_labels_is_refused() {
    static OPEN_NEW: CustomType = CustomType::enumeration(&["open", "new"]).named(TypeName::new(
        None,
        "status",
        r#""status""#,
    ));
    static OPEN_NEW_SET: CustomType = CustomType::set(&OPEN_NEW);

    let other = || {
        Plan::new()
            .create_type(&OPEN_NEW)
            .create_table(seen("shipped", &OPEN_NEW_SET))
    };
    let error =
        Migrations::from_database("primary", attributes::postgres(&["open", "done", "new"]))
            .attributes_from(&catalog(&[planned(first(), create)]))
            .attributes_from(&catalog(&[planned(first(), other)]))
            .generate(&mut Vec::new())
            .expect_err("`done` and `new` have the same bit");

    assert!(
        matches!(error, Error::Schema(SchemaError::ContradictedBits { .. })),
        "{error}"
    );
}

/// SQL saves the rows of a table that is dropped and made again for an enum
/// with a new first variant, and puts them back.
#[test]
fn rows_that_sql_saves_from_a_table_made_again_are_not_read_as_other_variants() {
    let created = || Plan::new().create_table(seen("orders", &WATCHED_SET));
    let moved = || made_again(&MOVED_SET);
    let kept = || made_again(&SAID_SET);

    for error in both(
        &[planned(first(), created), planned(second(), moved)],
        Engine::Sqlite,
    ) {
        let error = error.expect_err("rows have other bits");

        assert!(
            matches!(error, Error::Schema(SchemaError::ContradictedBits { .. })),
            "{error}"
        );
    }

    for source in both(
        &[planned(first(), created), planned(second(), kept)],
        Engine::Sqlite,
    ) {
        let source = source.expect("the enum says the bits of the rows");

        assert!(
            source.contains("New = 2,") && source.contains("Open = 0,"),
            "{source}"
        );
    }
}
