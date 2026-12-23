//! Enums the application is ahead of the steps with: it lists a label, says its
//! bit, or has a set of the enum, before a step makes it so.

use super::*;

static STARTED: CustomType = status(&["started", "done"]);

static STARTED_SET: CustomType = CustomType::set(&STARTED);

/// `invoices`, a table of a set of [`LISTED`].
fn list() -> Plan {
    Plan::new().create_table(typed("invoices", &LISTED, &LISTED_SET))
}

fn add_late() -> Plan {
    Plan::new().alter_type(
        STATUS,
        TypeChange::AddValue {
            value: "late",
            position: ValuePosition::Before("new"),
        },
    )
}

/// Names the column of [`watched`] again, as one of `set`.
fn comment(set: &'static CustomType) -> Plan {
    let column = ColumnDef::new("seen", ColumnType::Custom(set)).comment("who saw it");

    Plan::new().comment_column(TableRef::new("orders"), column)
}

#[test]
fn a_label_an_enum_only_lists_has_the_bit_its_step_gives_it() {
    let started = || Plan::new().create_table(typed("invoices", &STARTED, &STARTED_SET));

    assert_eq!(
        on_postgres(&[create, list, add_new], None),
        (SAID_BITS.to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[create, list, add_new, add_late], None),
        ("late=3 new=2 open=0 done=1".to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[create, started, start], None),
        ("started=0 done=1".to_owned(), None)
    );
}

/// The bit a listed label would have next is nobody's yet.
#[test]
fn a_label_an_enum_only_lists_takes_no_bit_another_one_is_told() {
    assert_eq!(
        on_postgres(&[create_type, list, watch_said, add_new], None),
        (SAID_BITS.to_owned(), None)
    );
}

fn create_type() -> Plan {
    Plan::new().create_type(&CREATED)
}

/// PostgreSQL keeps a set as bits, so its column may come before the type.
#[test]
fn a_type_made_after_its_sets_has_the_bits_they_say() {
    assert_eq!(
        on_postgres(&[watch_said, make], None),
        (SAID_BITS.to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[make, watch_said], None),
        (SAID_BITS.to_owned(), None)
    );
}

/// Where only labels are known of both, the rows of the sets may be of either.
#[test]
fn a_type_made_after_its_sets_in_another_order_contradicts_them() {
    let watch = || Plan::new().create_table(watched(&CREATED_SET));

    assert_eq!(on_postgres(&[watch, make], None).1, contradicted("done"));
}

/// Drops `orders` and makes it again as a set of `set`.
fn again(set: &'static CustomType) -> Plan {
    Plan::new()
        .drop_table(TableRef::new("orders"))
        .create_table(watched(set))
}

#[test]
fn a_table_made_again_in_the_plan_that_drops_it_starts_anew() {
    let listed: fn() -> Plan = || Plan::new().create_table(watched(&CREATED_SET));
    let said = || Plan::new().create_table(watched(&CREATED_BY_APP_SET));
    let list_again: fn() -> Plan = || again(&LATER_SET);
    let say_again = || again(&MOVED_SET);

    for plans in [[listed, list_again], [said, say_again]] {
        for engine in [Engine::MySql, Engine::Sqlite] {
            let enums = declared(engine, &plans, None);

            assert_eq!(enums.len(), 1, "{engine:?}");
            assert_eq!(bits(&enums[0]), ("new=0 open=1 done=2".to_owned(), None));
        }
    }
}

/// Drops `orders` once SQL has made what is to take its place, as SQLite has
/// it done.
#[cfg(feature = "schema")]
fn copy() -> Plan {
    Plan::new()
        .sql("CREATE TABLE copied (seen INTEGER NOT NULL)")
        .drop_table(TableRef::new("orders"))
}

/// Gives what [`copy`] made its name.
#[cfg(feature = "schema")]
const RENAME_COPY: &str = "ALTER TABLE copied RENAME TO orders";

#[cfg(feature = "schema")]
#[test]
fn a_table_that_sql_makes_again_keeps_its_bits() {
    let alone = || copy().sql(RENAME_COPY);
    let beside = || {
        copy()
            .create_table(typed("invoices", &MOVED, &MOVED_SET))
            .sql(RENAME_COPY)
    };
    let after = |plan| {
        followed_bits(
            Engine::Sqlite,
            &[up("1", watch_said, None), up("2", plan, None)],
        )
    };

    assert_eq!(after(alone), (SAID_BITS.to_owned(), None));
    assert_eq!(after(beside).1, contradicted("done"));
}

/// A step that only comments on a column names its enum too.
#[test]
fn a_comment_on_a_column_tells_the_bits_of_its_enum() {
    let created = || {
        Plan::new()
            .create_type(&LATER)
            .create_table(watched(&LATER_SET))
    };
    let say = || comment(&SAID_SET);
    let say_other = || comment(&MOVED_SET);

    assert_eq!(
        declared_bits(&[created, say], None),
        (SAID_BITS.to_owned(), None)
    );
    assert_eq!(
        declared_bits(&[created, say, say_other], None).1,
        contradicted("done")
    );
}
