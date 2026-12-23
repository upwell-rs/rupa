//! What the route sends for the steps of a target.

use super::*;
use crate::Policy;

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
        context.follow_body(&(), Some(&plan), &[]);
    }

    let (sent, _) = route
        .execution(
            version("9"),
            Some(&renamed("new", "open")),
            0,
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

#[test]
fn a_named_type_is_written_as_the_plans_left_it() {
    static NAMED: CustomType = CustomType::by_name(TypeName::new(None, "status", r#""status""#));
    static TAGS: CustomType = CustomType::set(&NAMED);
    static CODE: CustomType =
        CustomType::by_name(TypeName::new(None, "varchar(20)", r#""varchar(20)""#));
    let plans: [fn() -> Plan; 3] = [
        || orders(&FIRST),
        || renamed("paid", "settled"),
        || {
            Plan::new().create_table(
                table("invoices", &NAMED)
                    .column(ColumnDef::new("tags", ColumnType::Custom(&TAGS)))
                    .column(ColumnDef::new("code", ColumnType::Custom(&CODE))),
            )
        },
    ];
    let migrations: Vec<Planned<Fixture>> = ["1", "2", "3"]
        .into_iter()
        .zip(plans)
        .map(|(version, plan)| Fixture::new(metadata(version, MigrationKind::Incremental), plan))
        .map(Fixture::planned)
        .collect();
    let catalog = catalog(&migrations);
    let columns = [
        (
            Engine::Postgres,
            [
                "\"status\" \"status\"",
                "\"tags\" BIT(64)",
                "\"code\" varchar(20)",
            ],
        ),
        (
            Engine::MySql,
            [
                "`status` ENUM('new', 'settled')",
                "`tags` SET('new', 'settled')",
                "`code` varchar(20)",
            ],
        ),
        (
            Engine::Sqlite,
            [
                "\"status\" VARCHAR(256)",
                "\"tags\" INTEGER",
                "\"code\" varchar(20)",
            ],
        ),
    ];

    for (engine, columns) in columns {
        let dialect = engine.dialect();
        let route = catalog.route(&history(&["1", "2"]), None, dialect);
        let Execution::Static(scripts) = &sent(&catalog, route, &["3"], dialect)[0] else {
            panic!("a table is created in one step");
        };

        catalog
            .check(dialect, &[Policy::TransactionalRequired])
            .expect("a valid catalog");

        for column in columns {
            assert!(scripts[0].contains(column), "{column} in {}", scripts[0]);
        }
    }
}
