//! Columns SQL made or changed on MySQL, which list the labels of an enum
//! without its name.

use super::*;
use crate::fold::labels::LabelChange;
use crate::fold::names::Name;

static PLAIN: CustomType = CustomType::enumeration(&["new", "paid"]);

/// Whether renaming a label of the enum after `plans` may miss a column.
fn may_miss(plans: &[Plan]) -> bool {
    checked(Engine::MySql, plans).may_miss(
        Name::from(STATUS_REF),
        LabelChange::Rename {
            from: "new",
            to: "open",
        },
    )
}

#[test]
fn a_column_sql_made_with_the_labels_may_be_one_of_the_enum() {
    for (sql, expected) in [
        ("CREATE TABLE notes (s ENUM('new', 'paid'))", true),
        ("CREATE TABLE notes (s SET('new', 'paid'))", true),
        ("ALTER TABLE orders ADD s ENUM('new', 'paid')", true),
        ("ALTER TABLE elsewhere ADD s ENUM('new', 'paid')", true),
        ("CREATE TABLE notes (s ENUM('paid', 'new'))", false),
        ("CREATE TABLE notes (s ENUM('new'), t VARCHAR(9))", false),
        (
            "ALTER TABLE orders MODIFY status ENUM('new', 'paid') NOT NULL",
            false,
        ),
    ] {
        assert_eq!(
            may_miss(&[typed(), Plan::new().sql(sql)]),
            expected,
            "{sql}"
        );
    }
}

#[test]
fn a_column_a_step_made_of_an_unnamed_enum_is_none_whatever_sql_does_to_it() {
    let plain = Plan::new().create_table(
        Table::named("plain").column(ColumnDef::new("kind", ColumnType::Custom(&PLAIN))),
    );

    for sql in [
        "ALTER TABLE plain MODIFY kind ENUM('new', 'paid') NOT NULL",
        "ALTER TABLE plain CHANGE kind sort ENUM('new', 'paid')",
        "ALTER TABLE plain ALTER kind SET DEFAULT 'new'",
        "ALTER TABLE plain RENAME simple",
    ] {
        assert!(
            !may_miss(&[typed(), plain.clone(), Plan::new().sql(sql)]),
            "{sql}"
        );
    }
}

#[test]
fn a_change_follows_the_columns_sql_moved_and_restated() {
    let plans = [
        typed(),
        Plan::new().sql(
            "RENAME TABLE orders TO sales;
             ALTER TABLE sales CHANGE status state ENUM('new', 'late', 'paid') NOT NULL, DROP past",
        ),
    ];

    assert_eq!(
        changes(Engine::MySql, &plans, &rename("new", "open")),
        [(
            "sales.state".to_owned(),
            "new late paid".to_owned(),
            "open late paid".to_owned()
        )]
    );
}
