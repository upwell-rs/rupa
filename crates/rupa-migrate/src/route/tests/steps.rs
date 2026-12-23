//! What the route sends for the steps of a target.

use super::*;

#[test]
fn a_step_sends_the_same_however_the_target_got_there() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let all = ["1", "2", "3", "4", "5"];

    for dialect in PORTABLE {
        let fresh = sent(&catalog, catalog.route(&[], None, dialect), &all, dialect);

        for ran in 1..all.len() {
            let route = catalog.route(&history(&all[..ran]), None, dialect);

            assert_eq!(
                sent(&catalog, route, &all[ran..], dialect),
                fresh[ran..],
                "{ran} ran on {dialect:?}"
            );
        }

        for source in [snapshot_source(), CoverageSource::Adoption { id: 1 }] {
            let coverage = covered(source);

            for (installed, rest) in [(&[][..], &all[3..]), (&["4"], &all[4..])] {
                let route = catalog.route(&history(installed), Some(&coverage), dialect);

                assert_eq!(
                    sent(&catalog, route, rest, dialect),
                    fresh[all.len() - rest.len()..],
                    "{:?}, then {installed:?} on {dialect:?}",
                    coverage.source
                );
            }
        }
    }
}

#[test]
fn the_steps_show_the_labels_and_columns_the_plans_left() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let scripts = |dialect, versions: &[&str]| -> Vec<String> {
        sent(
            &catalog,
            catalog.route(&[], None, dialect),
            versions,
            dialect,
        )
        .into_iter()
        .flat_map(|execution| match execution {
            Execution::Static(scripts) | Execution::Partial(scripts) => scripts,
            Execution::Opaque => panic!("the plans are known"),
        })
        .collect()
    };
    let all = ["1", "2", "3", "4", "5"];
    let mysql = scripts(DialectId::MySql, &all);
    let sqlite = scripts(DialectId::Sqlite, &all);

    assert_eq!(mysql[0], "", "the type itself");
    assert_eq!(
        mysql[2],
        "ALTER TABLE `orders` MODIFY COLUMN `status` enum('draft','new','paid') ..."
    );
    assert_eq!(
        mysql[3].lines().nth(1),
        Some("UPDATE `orders` SET `status` = 'it''s settled' WHERE `status` = 'paid';")
    );
    assert!(
        mysql[4].contains("ENUM('draft', 'new', 'it''s settled')"),
        "a new table takes the labels as they are: {}",
        mysql[4]
    );
    assert!(mysql[6].contains("`sales`") && mysql[6].contains("`invoices`"));
    assert_eq!(sqlite[2], "", "a new label changes nothing");
    assert_eq!(
        sqlite[3],
        r#"UPDATE "orders" SET "status" = 'it''s settled' WHERE "status" = 'paid'"#
    );
}

#[test]
fn a_checksum_ignores_the_migrations_before_it() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let alone = [
        Fixture::new(metadata("1", MigrationKind::Incremental), || orders(&LATER)).planned(),
        Fixture::new(metadata("4", MigrationKind::Incremental), add_invoices).planned(),
        Fixture::new(metadata("5", MigrationKind::Incremental), open_drafts).planned(),
    ];
    let alone = Catalog::new("primary", VersionScheme::Numbered, &alone).expect("a valid catalog");

    for dialect in PORTABLE {
        let checksums = |catalog: &Catalog<'_, Planned<Fixture>>| -> Vec<_> {
            catalog
                .incrementals()
                .filter(|entry| ["4", "5"].contains(&entry.version.to_string().as_str()))
                .map(|entry| entry.checksum_for(dialect))
                .collect()
        };

        assert_eq!(checksums(&catalog), checksums(&alone), "{dialect:?}");
    }
}

#[test]
fn a_contradiction_the_check_let_through_loses_no_column() {
    let mut route = Route::of([], DialectId::MySql);
    let context = route.0.as_mut().expect("MySQL has no enum types");

    for plan in [
        orders(&FIRST),
        Plan::new().create_table(table("orders", &FIRST)),
        Plan::new().drop_type(STATUS, TypeKind::Composite),
    ] {
        context.follow_body(&(), Some(&plan));
    }

    let (sent, _) = route
        .execution(
            version("9"),
            Some(&renamed("new", "open")),
            DialectId::MySql,
        )
        .expect("the plans render");

    assert!(
        matches!(&sent, Execution::Partial(scripts) if scripts[0].contains("UPDATE `orders`")),
        "{sent:?}"
    );
}

#[test]
fn a_script_leaves_the_columns_of_an_enum_in_doubt() {
    let dialect = DialectId::MySql;
    let create = SchemaOp::CreateType(FIRST);
    let rename = SchemaOp::AlterType {
        ty: STATUS,
        change: TypeChange::RenameValue {
            from: "new",
            to: "open",
        },
    };

    for script in [None, Some("CALL cleanup()")] {
        let mut route = Route::of([], dialect);

        assert_eq!(route.follow(version("1"), &create, dialect), None);

        if let Some(sql) = script {
            route.script(sql);
        }

        let warned = route.follow(version("2"), &rename, dialect);

        assert_eq!(warned.is_some(), script.is_some(), "{warned:?}");
    }
}

#[cfg(feature = "schema")]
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

#[cfg(feature = "schema")]
#[test]
fn a_step_changes_the_columns_a_script_restated_and_moved() {
    let dialect = DialectId::MySql;
    let mut route = Route::of([], dialect);

    route
        .execution(version("1"), Some(&orders(&FIRST)), dialect)
        .expect("the plans render");
    route.script(
        "ALTER TABLE orders CHANGE status state ENUM('new', 'paid', 'late') NOT NULL;
         RENAME TABLE orders TO sales",
    );
    route.end();

    let (sent, warned) = route
        .execution(version("2"), Some(&renamed("new", "open")), dialect)
        .expect("the plans render");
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

/// What the route on SQLite sends to rename a label after `script` ran on a
/// table of the enum, and what it warns of.
#[cfg(feature = "schema")]
fn renamed_after(script: &str) -> (Vec<String>, Vec<Warning>) {
    let dialect = DialectId::Sqlite;
    let mut route = Route::of([], dialect);

    route
        .execution(version("1"), Some(&orders(&FIRST)), dialect)
        .expect("the plans render");
    route.script(script);
    route.end();

    let (sent, warned) = route
        .execution(version("2"), Some(&renamed("new", "open")), dialect)
        .expect("the plans render");
    let (Execution::Static(scripts) | Execution::Partial(scripts)) = sent else {
        panic!("the plan is known");
    };

    (scripts, warned)
}

#[cfg(feature = "schema")]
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
        let (scripts, warned) = renamed_after(script);

        assert_eq!(scripts, [update(table, column)], "{script}");
        assert_eq!(warned, [], "{script}");
    }
}

#[cfg(feature = "schema")]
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
        let (_, warned) = renamed_after(script);

        assert_eq!(warned.len(), count, "{script}: {warned:?}");
    }
}
