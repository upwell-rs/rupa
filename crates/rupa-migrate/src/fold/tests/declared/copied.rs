//! The bits of rows that SQL may copy out of a set and back in the migration that
//! drops the set and makes it again.

use rupa_core::schema::SchemaOp;

use super::*;

const CREATE_COPY: &str = "CREATE TABLE copied (seen INTEGER NOT NULL)";
const SAVE: &str = "INSERT INTO copied SELECT seen FROM orders";
const RESTORE: &str = "INSERT INTO orders SELECT seen FROM copied";

/// Makes `orders` again as a table of `set`, with the rows SQL saves.
fn remake(set: &'static CustomType) -> Plan {
    Plan::new()
        .sql(CREATE_COPY)
        .sql(SAVE)
        .drop_table(TableRef::new("orders"))
        .create_table(watched(set))
        .sql(RESTORE)
}

fn watch_as_app() -> Plan {
    Plan::new().create_table(watched(&CREATED_BY_APP_SET))
}

/// Asserts that both ways of generating doubt the set `plans` leave like this,
/// on every engine that stores bits.
fn assert_doubt(plans: &[fn() -> Plan], expected: &Option<BitDoubt>) {
    for engine in [Engine::Postgres, Engine::Sqlite] {
        assert_eq!(declared_doubt(engine, plans), *expected, "{engine:?}");
    }
}

#[test]
fn a_set_made_again_beside_sql_contradicts_other_bits() {
    let with_bits: fn() -> Plan = || remake(&MOVED_SET);
    let without: fn() -> Plan = || remake(&LATER_SET);

    for plan in [with_bits, without] {
        assert_doubt(&[watch_as_app, plan], &contradicted("done"));
        assert_doubt(&[watch_created, plan], &contradicted("done"));
    }
}

#[test]
fn a_set_made_again_beside_sql_may_have_the_same_bits() {
    let same: fn() -> Plan = || remake(&CREATED_SET);
    let said: fn() -> Plan = || remake(&SAID_SET);

    for plan in [same, said] {
        assert_doubt(&[watch_as_app, plan], &None);
        assert_doubt(&[watch_created, plan], &None);
    }
}

#[test]
fn a_set_made_again_by_steps_alone_starts_anew() {
    let again: fn() -> Plan = || {
        Plan::new()
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&MOVED_SET))
    };
    let later: fn() -> Plan = || Plan::new().sql("SELECT 1");

    assert_doubt(&[watch_as_app, again, later], &None);
}

/// The new sets are in another table, or a column of the same table.
#[test]
fn a_set_of_an_enum_made_again_beside_sql_contradicts_other_bits() {
    let watch: fn() -> Plan = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&CREATED_SET))
    };
    let table: fn() -> Plan = || {
        Plan::new()
            .sql(CREATE_COPY)
            .sql(SAVE)
            .drop_table(TableRef::new("orders"))
            .drop_type(STATUS, TypeKind::Enum)
            .create_type(&LATER)
            .create_table(Table::named("invoices").column(seen(&LATER_SET)))
            .sql("INSERT INTO invoices SELECT seen FROM copied")
    };
    let column: fn() -> Plan = || {
        Plan::new()
            .sql(CREATE_COPY)
            .sql(SAVE)
            .drop_column(TableRef::new("orders"), "seen")
            .drop_type(STATUS, TypeKind::Enum)
            .create_type(&LATER)
            .schema(SchemaOp::AddColumn {
                table: TableRef::new("orders"),
                column: seen(&LATER_SET),
            })
            .sql(RESTORE)
    };

    for plan in [table, column] {
        assert_doubt(&[watch, plan], &contradicted("done"));
    }
}

/// The type is dropped before the table, so that SQLite's column is of no enum.
#[test]
fn a_set_of_a_dropped_enum_keeps_its_bits_beside_sql() {
    let watch: fn() -> Plan = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&CREATED_SET))
    };
    let plan: fn() -> Plan = || {
        drop_status()
            .sql(CREATE_COPY)
            .sql(SAVE)
            .drop_table(TableRef::new("orders"))
            .create_type(&LATER)
            .create_table(Table::named("invoices").column(seen(&LATER_SET)))
            .sql("INSERT INTO invoices SELECT seen FROM copied")
    };

    assert_doubt(&[watch, plan], &contradicted("done"));
}

/// The enum has no name, so only the column tells what the rows were.
#[test]
fn a_set_without_a_name_made_again_beside_sql_contradicts_other_bits() {
    static BEFORE: CustomType = CustomType::enumeration(&["open", "done"]);
    static BEFORE_SET: CustomType = CustomType::set(&BEFORE);
    static AFTER: CustomType = CustomType::enumeration(&["new", "open", "done"]);
    static AFTER_SET: CustomType = CustomType::set(&AFTER);

    let mut folder = Folder::new(Engine::Sqlite);

    for plan in [
        Plan::new().create_table(watched(&BEFORE_SET)),
        remake(&AFTER_SET),
    ] {
        folder.plan("a plan", &plan).expect("the plan folds");
    }

    assert_eq!(folder.unnamed_sets()[0].doubt, contradicted("done"));
}

#[test]
fn mysql_stores_labels_and_no_bits() {
    let plan: fn() -> Plan = || remake(&MOVED_SET);

    assert_eq!(declared_doubt(Engine::MySql, &[watch_as_app, plan]), None);
}
