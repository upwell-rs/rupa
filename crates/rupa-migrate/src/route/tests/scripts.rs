//! What the route sends for the steps of a target after a script.

use super::*;

/// What the route on `dialect` sends to rename a label after `script` ran on a
/// table of the enum, and what it warns of.
fn renamed_after(dialect: DialectId, script: &str) -> (Execution, Vec<Warning>) {
    let mut route = Route::of([], dialect);

    route
        .execution(version("1"), Some(&orders(&FIRST)), dialect)
        .expect("the plans render");
    route.script(script);
    route.end();
    route
        .execution(version("2"), Some(&renamed("new", "open")), dialect)
        .expect("the plans render")
}

/// The scripts of [`renamed_after`] on SQLite, and the warnings.
fn on_sqlite(script: &str) -> (Vec<String>, Vec<Warning>) {
    let (sent, warned) = renamed_after(DialectId::Sqlite, script);
    let (Execution::Static(scripts) | Execution::Partial(scripts)) = sent else {
        panic!("the plan is known");
    };

    (scripts, warned)
}

#[test]
fn ending_a_body_lets_its_next_statements_be_read() {
    let mut route = Route(Some(Context::new(Engine::Postgres, Mode::Check)));
    let tables = |route: &Route| -> Vec<String> {
        let context = route.0.clone().expect("it follows");

        context
            .finish()
            .tables
            .into_iter()
            .map(|table| table.name)
            .collect()
    };
    let create = "CREATE TABLE t (id int)";

    route.script("SET LOCAL search_path = app");
    route.script(create);

    assert_eq!(tables(&route), Vec::<String>::new());

    route.end();
    route.script(create);

    assert_eq!(tables(&route), ["t"]);
}

#[test]
fn a_step_changes_the_columns_a_script_restated_and_moved() {
    let (sent, warned) = renamed_after(
        DialectId::MySql,
        "ALTER TABLE orders CHANGE status state ENUM('new', 'paid', 'late') NOT NULL;
         RENAME TABLE orders TO sales",
    );
    let Execution::Partial(scripts) = &sent else {
        panic!("a change of a column: {sent:?}");
    };

    assert_eq!(warned, []);
    assert!(
        scripts
            .iter()
            .any(|sql| sql.contains("UPDATE `sales`") && sql.contains("`state`")),
        "{scripts:?}"
    );
    assert!(
        scripts
            .iter()
            .any(|sql| sql.contains("enum('open','paid','late')")),
        "{scripts:?}"
    );
}

#[test]
fn a_step_changes_the_columns_of_a_table_sqlite_makes_again() {
    let update = |table: &str, column: &str| {
        format!(r#"UPDATE "{table}" SET "{column}" = 'open' WHERE "{column}" = 'new'"#)
    };

    for (script, table, column) in [
        (
            "CREATE TABLE new_orders (id INTEGER PRIMARY KEY, status TEXT NOT NULL);
             INSERT INTO new_orders (status) SELECT status FROM orders;
             DROP TABLE orders;
             ALTER TABLE new_orders RENAME TO orders",
            "orders",
            "status",
        ),
        (
            "ALTER TABLE orders RENAME TO old_orders;
             CREATE TABLE orders (status TEXT);
             DROP TABLE old_orders",
            "orders",
            "status",
        ),
        (
            "ALTER TABLE orders RENAME COLUMN status TO state;
             ALTER TABLE orders RENAME TO sales",
            "sales",
            "state",
        ),
        (
            "ALTER TABLE orders ADD COLUMN other TEXT;
             UPDATE orders SET other = status;
             ALTER TABLE orders DROP COLUMN status;
             ALTER TABLE orders RENAME COLUMN other TO status",
            "orders",
            "status",
        ),
    ] {
        let (scripts, warned) = on_sqlite(script);

        assert_eq!(scripts, [update(table, column)], "{script}");
        assert_eq!(warned, [], "{script}");
    }
}

#[test]
fn a_text_column_that_may_be_of_the_enum_is_warned_of() {
    let plain = "CREATE TABLE sales (status TEXT)";
    let checked = "CREATE TABLE sales (state TEXT CHECK (state IN ('new', 'paid')))";
    let alone = "DROP TABLE orders; CREATE TABLE sales (state TEXT)";

    for (script, count) in [
        (plain, 0),
        (checked, 1),
        (alone, 1),
        ("DROP TABLE orders", 0),
    ] {
        let (_, warned) = on_sqlite(script);

        assert_eq!(warned.len(), count, "{script}: {warned:?}");
    }
}
