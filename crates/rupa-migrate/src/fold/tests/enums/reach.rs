//! Which columns a step on an enum reaches where the engine has no enum
//! types, whatever made, renamed or dropped them.

use super::*;

#[test]
fn a_change_reaches_every_column_under_its_current_name() {
    let moved = Plan::new()
        .rename_table(ORDERS, "sales")
        .rename_column(TableRef::new("sales"), "status", "state")
        .add_column_to(NOTES, status("mood"))
        .create_table(Table::named("gone").column(status("status")))
        .drop_table(TableRef::new("gone"));

    for engine in PORTABLE {
        assert_eq!(
            changes(
                engine,
                &[typed(), moved.clone()],
                &add("draft", ValuePosition::Before("paid"))
            ),
            ["sales.state", "sales.past", "notes.mood"].map(|column| (
                column.to_owned(),
                "new paid".to_owned(),
                "new draft paid".to_owned()
            )),
            "{engine:?}"
        );
    }
}

#[test]
fn a_dropped_enum_lets_go_of_columns_a_sql_step_may_have_dropped() {
    let plans = [
        typed(),
        Plan::new().sql("ALTER TABLE orders DROP COLUMN status"),
        Plan::new().drop_type(STATUS_REF, TypeKind::Enum),
        Plan::new().create_type(&STATUS),
    ];

    for engine in PORTABLE {
        assert_eq!(
            changes(engine, &plans, &add("late", ValuePosition::Last)),
            [],
            "the set isn't one of the new enum on {engine:?}"
        );
    }
}

#[test]
fn a_set_of_a_dropped_enum_isnt_one_of_the_next_of_its_name() {
    static NEXT: CustomType =
        CustomType::enumeration(&["open"]).named(TypeName::new(None, "status", r#""status""#));

    let plans = [
        typed(),
        Plan::new()
            .drop_column(ORDERS, "status")
            .drop_type(STATUS_REF, TypeKind::Enum)
            .create_type(&NEXT),
    ];

    for engine in PORTABLE {
        assert_eq!(
            changes(engine, &plans, &rename("open", "ready")),
            [],
            "{engine:?}"
        );
    }
}

#[test]
fn a_column_whose_type_is_named_with_a_schema_changes_too() {
    static QUALIFIED: CustomType = CustomType::enumeration(&["new", "paid"]).named(TypeName::new(
        Some("public"),
        "status",
        r#""public"."status""#,
    ));

    let plans = [
        typed(),
        Plan::new().add_column_to(
            ORDERS,
            ColumnDef::new("next", ColumnType::Custom(&QUALIFIED)),
        ),
    ];

    for engine in PORTABLE {
        let changed: Vec<_> = changes(engine, &plans, &add("late", ValuePosition::Last))
            .into_iter()
            .map(|(column, ..)| column)
            .collect();

        assert_eq!(
            changed,
            ["orders.status", "orders.past", "orders.next"],
            "{engine:?}"
        );
    }
}

#[test]
fn a_column_of_a_table_no_step_made_moves_with_the_steps_on_it() {
    let moved = || {
        Plan::new()
            .create_type(&STATUS)
            .add_column_to(NOTES, status("mood"))
            .add_column_to(NOTES, status("lost"))
            .add_column_to(AUTHORS, status("mood"))
            .rename_table(NOTES, "entries")
            .rename_column(TableRef::new("entries"), "mood", "state")
            .drop_column(TableRef::new("entries"), "lost")
            .drop_table(AUTHORS)
    };
    let step = add("late", ValuePosition::Last);
    let expected = |before: &str| {
        vec![(
            "entries.state".to_owned(),
            before.to_owned(),
            format!("{before} late"),
        )]
    };

    for engine in PORTABLE {
        assert_eq!(changes(engine, &[moved()], &step), expected("new paid"));
    }

    let restated = Plan::new().comment_column(
        TableRef::new("entries"),
        ColumnDef::new("state", ColumnType::Custom(&STATUS)).comment("how it is"),
    );
    let relabelled = plan([rename("paid", "settled")]);

    assert_eq!(
        changes(Engine::MySql, &[moved(), relabelled, restated], &step),
        expected("new settled"),
        "a restated column has the labels of now"
    );
}

#[test]
fn a_comment_tells_mysql_of_a_column_a_sql_step_made() {
    let commented = |table| Plan::new().comment_column(table, status("mood").comment("how it is"));
    let plans = [
        Plan::new().create_type(&STATUS).create_table(notes()),
        Plan::new().sql("ALTER TABLE notes ADD mood ENUM('new', 'paid') NOT NULL"),
        commented(NOTES),
        commented(AUTHORS),
    ];
    let changed: Vec<_> = changes(Engine::MySql, &plans, &add("late", ValuePosition::Last))
        .into_iter()
        .map(|(column, ..)| column)
        .collect();

    assert_eq!(changed, ["notes.mood", "authors.mood"]);
}

#[test]
fn sqlite_changes_a_column_whatever_labels_its_steps_gave_it() {
    let made = [Plan::new().create_table(orders())];
    let kept = ["orders.status", "orders.past"].map(|column| {
        (
            column.to_owned(),
            "new paid".to_owned(),
            "new paid".to_owned(),
        )
    });

    for step in [
        add("late", ValuePosition::Before("lost")),
        rename("lost", "found"),
    ] {
        assert_eq!(changes(Engine::Sqlite, &made, &step), kept, "{step:?}");
    }
}
