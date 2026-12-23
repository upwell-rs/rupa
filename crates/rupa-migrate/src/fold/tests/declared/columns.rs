//! Which enums are declared, and which columns are theirs.

use super::*;

#[test]
fn the_default_schema_is_left_out() {
    let named = || {
        Plan::new().create_type(&IN_PUBLIC).create_table(
            Table::at(TableRef::with_schema("public", "orders"))
                .column(ColumnDef::new("seen", ColumnType::Custom(&PUBLIC_SET))),
        )
    };
    let enums = declared(Engine::Postgres, &[named], None);

    assert_eq!(enums.len(), 1);
    assert_eq!(enums[0].schema, None);
    assert_eq!(enums[0].columns.len(), 1);
    assert_eq!(enums[0].columns[0].schema, None);
}

#[test]
fn a_type_named_with_and_without_its_schema_is_one_enum() {
    let plan = || {
        Plan::new()
            .create_type(&IN_PUBLIC)
            .create_table(typed("orders", &CREATED, &CREATED_SET))
    };
    let enums = declared(Engine::Postgres, &[plan], None);

    assert_eq!(enums.len(), 1, "{enums:?}");
    assert_eq!(enums[0].columns.len(), 2);
}

#[test]
fn an_enum_only_columns_name_is_declared_without_types() {
    let tables = || {
        Plan::new()
            .create_table(typed("orders", &CREATED, &CREATED_SET))
            .create_table(typed("invoices", &LATER, &LATER_SET))
    };

    for engine in [Engine::MySql, Engine::Sqlite] {
        let enums = declared(engine, &[tables], None);
        let columns: Vec<_> = enums
            .iter()
            .flat_map(|own| &own.columns)
            .map(|own| (own.table.as_str(), own.column.as_str(), own.form))
            .collect();

        assert_eq!(enums.len(), 1);
        assert_eq!(bits(&enums[0]), ("new=2 open=0 done=1".to_owned(), None));
        assert_eq!(
            columns,
            [
                ("orders", "status", DeclaredForm::One),
                ("orders", "seen", DeclaredForm::Set),
                ("invoices", "status", DeclaredForm::One),
                ("invoices", "seen", DeclaredForm::Set),
            ]
        );
    }
}

#[test]
fn a_set_column_added_to_a_table_no_step_made_is_the_enums() {
    let created: fn() -> Plan = || Plan::new().sql(OPAQUE).create_type(&CREATED);
    let unread = || Plan::new().sql(OPAQUE);

    for (engine, first) in Engine::ALL
        .into_iter()
        .flat_map(|engine| [(engine, created), (engine, unread)])
    {
        let migrations = [
            up("1", first, None),
            up(
                "2",
                || {
                    Plan::new().add_column_to(
                        NOTES,
                        ColumnDef::new("seen", ColumnType::Custom(&CREATED_SET)).nullable(),
                    )
                },
                None,
            ),
        ];
        let enums = Folder::followed_enums(engine, &catalog(&migrations));

        assert_eq!(enums.len(), 1, "{engine:?}");
        assert_eq!(enums[0].columns.len(), 1, "{engine:?}");
        assert_eq!(enums[0].columns[0].column, "seen");
    }
}

/// A snapshot written in SQL.
#[cfg(feature = "schema")]
fn in_sql(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => {
            "CREATE TYPE status AS ENUM ('new', 'open', 'done');
             CREATE TABLE orders (status status NOT NULL, seen bit(64) NOT NULL)"
        }
        Engine::MySql => {
            "CREATE TABLE orders (status ENUM('new', 'open', 'done') NOT NULL, \
             seen SET('new', 'open', 'done') NOT NULL)"
        }
        _ => "CREATE TABLE orders (status VARCHAR(256) NOT NULL, seen INTEGER NOT NULL)",
    }
}

#[cfg(feature = "schema")]
#[test]
fn a_snapshot_in_sql_keeps_the_enums_of_the_plans_it_covers() {
    let snapshots: [(Engine, fn() -> Plan); 3] = [
        (Engine::Postgres, || {
            Plan::new().sql(in_sql(Engine::Postgres))
        }),
        (Engine::MySql, || Plan::new().sql(in_sql(Engine::MySql))),
        (Engine::Sqlite, || Plan::new().sql(in_sql(Engine::Sqlite))),
    ];

    for (engine, squashed) in snapshots {
        let covered = [create(), add_new()];
        let migrations = [
            up("1", create, None),
            up("2", add_new, None),
            snapshot("2", squashed),
            up("3", start, None),
        ];
        let mut folder = Folder::new(engine);

        folder
            .script("2.sql", 1, in_sql(engine))
            .expect("the snapshot folds");
        folder.cover(
            None,
            ["1", "2"]
                .into_iter()
                .zip(covered.iter().map(CoveredBody::Plan)),
        );
        folder.plan("3", &start()).expect("the enum is known");

        let enums = folder.declared_enums();

        assert_eq!(enums.len(), 1, "{engine:?}");
        assert_eq!(bits(&enums[0]), ("new=2 started=0 done=1".to_owned(), None));
        assert_eq!(enums[0].columns.len(), 2, "{engine:?}");
        assert_eq!(enums, Folder::followed_enums(engine, &catalog(&migrations)));
    }
}
