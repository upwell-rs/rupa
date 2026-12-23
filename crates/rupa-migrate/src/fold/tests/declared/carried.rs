//! The bits of rows that SQL carries from one set to another, or back to one
//! that was made again.

use super::*;

/// [`MOVED`] without a name.
static NAMELESS: CustomType =
    CustomType::enumeration(&["new", "open", "done"]).with_bits(&[0, 1, 2]);

static NAMELESS_SET: CustomType = CustomType::set(&NAMELESS);

const CREATE_COPY: &str = "CREATE TABLE copied (seen INTEGER NOT NULL)";
const SAVE: &str = "INSERT INTO copied SELECT seen FROM orders";
const RESTORE: &str = "INSERT INTO orders SELECT seen FROM copied";

fn save() -> Plan {
    Plan::new().sql(CREATE_COPY).sql(SAVE)
}

fn restore() -> Plan {
    Plan::new().sql(RESTORE)
}

/// Saves the rows, makes the table again as one of `set`, and puts them
/// back.
fn remake(set: &'static CustomType) -> Plan {
    save()
        .drop_table(TableRef::new("orders"))
        .create_table(watched(set))
        .sql(RESTORE)
}

#[test]
fn rows_saved_from_a_table_made_again_keep_their_bits() {
    let with_bits: fn() -> Plan = || remake(&MOVED_SET);
    let without = || remake(&LATER_SET);

    for plan in [with_bits, without] {
        assert_eq!(
            declared_doubt(Engine::Sqlite, &[watch_created, plan]),
            contradicted("done")
        );
    }
}

#[test]
fn rows_saved_from_a_table_fit_an_enum_of_their_bits() {
    let same: fn() -> Plan = || remake(&CREATED_SET);
    let said = || remake(&SAID_SET);

    for plan in [same, said] {
        assert_eq!(declared_doubt(Engine::Sqlite, &[watch_created, plan]), None);
    }
}

#[test]
fn rows_saved_in_one_migration_come_back_in_a_later_one() {
    let again = || {
        Plan::new()
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
    };

    assert_eq!(
        declared_doubt(Engine::Sqlite, &[watch_created, save, again, restore]),
        contradicted("done")
    );
    assert_eq!(
        declared_doubt(Engine::Sqlite, &[watch_created, save, again]),
        None
    );
}

/// The SQL writes other tables, or runs before there is a set.
#[test]
fn sql_that_names_no_table_of_a_set_keeps_nothing() {
    let again = || {
        Plan::new()
            .sql("CREATE TABLE notes (id INTEGER PRIMARY KEY)")
            .sql("INSERT INTO notes (id) VALUES (1)")
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
            .sql("UPDATE notes SET id = 2")
    };
    let seed = || Plan::new().sql("INSERT INTO orders (seen) VALUES (1)");

    assert_eq!(
        declared_doubt(Engine::Sqlite, &[watch_created, again, seed]),
        None
    );
}

/// A comment comes first, and `WITH` before what writes.
#[test]
fn rows_are_followed_however_a_statement_starts() {
    let plan = || {
        Plan::new()
            .sql(CREATE_COPY)
            .sql("-- keep them\nWITH kept AS (SELECT seen FROM orders) INSERT INTO copied SELECT seen FROM kept")
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
            .sql("/* back */ INSERT INTO orders SELECT seen FROM copied")
    };

    assert_eq!(
        declared_doubt(Engine::Sqlite, &[watch_created, plan]),
        contradicted("done")
    );
}

/// The SQL that moves the rows names only the view.
#[test]
fn rows_are_followed_through_a_view() {
    let view = || {
        Plan::new()
            .sql(CREATE_COPY)
            .sql("CREATE VIEW all_seen AS SELECT seen FROM orders")
    };
    let plan = || {
        Plan::new()
            .sql("INSERT INTO copied SELECT seen FROM all_seen")
            .sql("DROP VIEW all_seen")
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
            .sql(RESTORE)
    };

    assert_eq!(
        declared_doubt(Engine::Sqlite, &[watch_created, view, plan]),
        contradicted("done")
    );
}

/// Neither the type nor the column with it is left when the others are made.
#[test]
fn rows_saved_from_a_dropped_type_and_column_keep_their_bits() {
    let created = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&CREATED_SET).column(ColumnDef::new("id", ColumnType::BigInt)))
    };
    let again = || {
        Plan::new()
            .sql("CREATE TABLE copied (id BIGINT NOT NULL, seen BIT(64) NOT NULL)")
            .sql("INSERT INTO copied SELECT id, seen FROM orders")
            .drop_column(TableRef::new("orders"), "seen")
            .drop_type(STATUS, TypeKind::Enum)
            .create_type(&LATER)
            .add_column_to(TableRef::new("orders"), seen(&LATER_SET))
            .sql("UPDATE orders SET seen = copied.seen FROM copied WHERE copied.id = orders.id")
    };

    assert_eq!(
        declared_doubt(Engine::Postgres, &[created, again]),
        contradicted("done")
    );
}

/// PostgreSQL's way to make an enum anew: the old one steps aside, and its
/// column goes once the rows are copied.
#[test]
fn rows_copied_from_the_sets_of_a_renamed_enum_keep_their_bits() {
    let created = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&CREATED_SET))
    };
    let again = || {
        Plan::new()
            .rename_type(STATUS, TypeKind::Enum, "other")
            .create_type(&LATER)
            .add_column_to(
                TableRef::new("orders"),
                ColumnDef::new("next", ColumnType::Custom(&LATER_SET)),
            )
            .sql("UPDATE orders SET next = seen")
            .drop_column(TableRef::new("orders"), "seen")
            .drop_type(OTHER_REF, TypeKind::Enum)
    };

    assert_eq!(
        declared_doubt(Engine::Postgres, &[created, again]),
        contradicted("done")
    );
}

/// The column alone tells whose rows they are.
#[test]
fn rows_saved_from_a_column_fit_no_enum_without_a_name_by_chance() {
    let mut folder = Folder::new(Engine::Sqlite);

    folder.plan("1", &watch_created()).expect("the plan folds");
    folder
        .plan("2", &remake(&NAMELESS_SET))
        .expect("the plan folds");

    let sets = folder.unnamed_sets();

    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].doubt, contradicted("done"));
}

/// The snapshot has neither the copy nor what the SQL before it did.
#[test]
fn rows_saved_before_a_snapshot_keep_their_bits() {
    let squashed = || {
        Plan::new()
            .create_table(watched(&LATER_SET))
            .sql(CREATE_COPY)
    };
    let gone = || {
        save()
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
    };
    let bits = followed_bits(
        Engine::Sqlite,
        &[
            up("1", watch_created, None),
            up("2", gone, None),
            snapshot("2", squashed),
            up("3", restore, None),
        ],
    );

    assert_eq!(bits.1, contradicted("done"));
}

/// SQL no one can read may save the rows as well as put them back.
#[test]
fn sql_no_one_can_read_may_carry_rows() {
    let again = || {
        Plan::new()
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&MOVED_SET))
    };
    let doubt = |plans: &[fn() -> Plan]| {
        let migrations: Vec<_> = ["1", "2", "3", "4"]
            .into_iter()
            .zip(plans)
            .map(|(version, plan)| up(version, *plan, None))
            .collect();

        followed_bits(Engine::Sqlite, &migrations).1
    };

    assert_eq!(
        doubt(&[watch_created, unread, again, unread]),
        contradicted("done")
    );
    assert_eq!(doubt(&[watch_created, unread, again]), None);
}

/// MySQL stores labels, which stay what they are.
#[test]
fn mysql_carries_labels_and_no_bits() {
    let plan = || {
        Plan::new()
            .sql("CREATE TABLE copied (seen VARCHAR(64) NOT NULL)")
            .sql(SAVE)
            .drop_table(TableRef::new("orders"))
            .create_table(watched(&LATER_SET))
            .sql(RESTORE)
    };

    assert_eq!(declared_doubt(Engine::MySql, &[watch_created, plan]), None);
}
