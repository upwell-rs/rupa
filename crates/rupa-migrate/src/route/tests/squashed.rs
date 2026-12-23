//! Which columns the route knows of on a target that starts from a snapshot
//! in SQL, which rupa can read but which doesn't name the enums.

use super::reach::{Body, covered_by, fresh_plan, incremental, opaque, warned};
use super::*;

/// The snapshot at `version` that runs `plan`.
fn snapshot(version: &'static str, plan: fn() -> Plan) -> Body {
    Body::Planned(Fixture::new(metadata(version, MigrationKind::Snapshot), plan).planned())
}

/// The table of [`LATER`] in the SQL of `engine`.
fn orders_in_sql(engine: Engine) -> fn() -> Plan {
    match engine {
        Engine::MySql => || {
            Plan::new()
                .sql(r"CREATE TABLE orders (status ENUM('draft', 'new', 'it''s settled') NOT NULL)")
        },
        _ => || Plan::new().sql("CREATE TABLE orders (status VARCHAR(256) NOT NULL)"),
    }
}

/// The same with the column under a name no plan gives it.
fn orders_by_another_name(engine: Engine) -> fn() -> Plan {
    match engine {
        Engine::MySql => || {
            Plan::new().sql(r"CREATE TABLE orders (state ENUM('draft', 'new', 'settled') NOT NULL)")
        },
        _ => || Plan::new().sql("CREATE TABLE orders (state VARCHAR(256) NOT NULL)"),
    }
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

/// The warning that migration `of` may miss columns of the enum.
fn may_miss(of: &str, dialect: DialectId) -> [Warning; 1] {
    [Warning::UnknownEnumColumns {
        version: version(of),
        dialect,
        ty: STATUS,
    }]
}

#[test]
fn a_snapshot_in_sql_leaves_the_enums_of_the_plans_it_covers() {
    for engine in [Engine::MySql, Engine::Sqlite] {
        let dialect = engine.dialect();
        let mut migrations = covered_by(snapshot("3", orders_in_sql(engine)));

        migrations.push(incremental("6", add_late));

        let catalog = catalog(&migrations);
        let later = ["4", "5", "6"];
        let expected = sent(
            &catalog,
            catalog.route(&history(&["1", "2", "3"]), None, dialect),
            &later,
            dialect,
        );
        let route = catalog.route(&[], Some(&covered(snapshot_source())), dialect);
        let plan = fresh_plan(&catalog, dialect);
        let steps: Vec<_> = plan
            .steps
            .into_iter()
            .skip(1)
            .map(|step| step.execution)
            .collect();

        assert_eq!(sent(&catalog, route, &later, dialect), expected);
        assert_eq!(steps, expected, "in the run of the snapshot on {dialect:?}");
        assert_eq!(plan.warnings, [], "{dialect:?}");
        assert_eq!(catalog.warnings(engine), [], "{dialect:?}");
    }
}

/// The columns of `invoices` are known, which says nothing of those the
/// snapshot made.
#[test]
fn a_column_the_snapshot_names_otherwise_is_warned_of() {
    for engine in [Engine::MySql, Engine::Sqlite] {
        let dialect = engine.dialect();
        let migrations = [
            incremental("1", || orders(&LATER)),
            snapshot("1", orders_by_another_name(engine)),
            incremental("4", || Plan::new().create_table(table("invoices", &LATER))),
            incremental("5", open_drafts),
        ];
        let catalog = catalog(&migrations);

        assert_eq!(
            fresh_plan(&catalog, dialect).warnings,
            may_miss("5", dialect)
        );
        assert_eq!(catalog.warnings(engine), may_miss("5", dialect));
    }
}

/// The column is missed under the enum's later name too, until the enum is
/// dropped: one made after that is another.
#[test]
fn a_missed_column_goes_with_its_enum() {
    let ty = TypeRef::named("state");
    let rename = || {
        Plan::new().alter_type(
            TypeRef::named("state"),
            TypeChange::RenameValue {
                from: "draft",
                to: "open",
            },
        )
    };

    for engine in [Engine::MySql, Engine::Sqlite] {
        let dialect = engine.dialect();
        let migrations = [
            incremental("1", || orders(&LATER)),
            snapshot("1", orders_by_another_name(engine)),
            incremental("2", || {
                Plan::new()
                    .create_table(table("invoices", &LATER))
                    .rename_type(STATUS, TypeKind::Enum, "state")
            }),
            incremental("3", rename),
            incremental("4", || {
                Plan::new()
                    .drop_table(TableRef::new("invoices"))
                    .rename_type(TypeRef::named("state"), TypeKind::Enum, "status")
                    .drop_type(STATUS, TypeKind::Enum)
                    .create_type(&LATER)
                    .create_table(table("sales", &LATER))
            }),
            incremental("5", open_drafts),
        ];

        assert_eq!(
            fresh_plan(&catalog(&migrations), dialect).warnings,
            [Warning::UnknownEnumColumns {
                version: version("3"),
                dialect,
                ty,
            }],
            "{dialect:?}"
        );
    }
}

/// The step can't change the column, whose labels SQL took away, and is no
/// error for it on a target that starts from the snapshot.
#[test]
fn a_mysql_column_with_labels_of_its_own_is_warned_of() {
    let dialect = DialectId::MySql;
    let migrations = [
        incremental("1", || orders(&LATER)),
        incremental("2", || {
            Plan::new().sql("ALTER TABLE orders MODIFY status ENUM('new') NOT NULL")
        }),
        snapshot("2", || {
            Plan::new().sql("CREATE TABLE orders (status ENUM('new') NOT NULL)")
        }),
        incremental("5", open_drafts),
    ];
    let catalog = catalog(&migrations);
    let snapshot = catalog.snapshots().next().expect("the snapshot");
    let route = catalog.route_from(snapshot, dialect);

    assert_eq!(
        warned(&catalog, route, "5", dialect),
        may_miss("5", dialect)
    );
}

/// The enum is dropped although a column may be of it, which no engine
/// without types refuses. What came before the snapshot isn't certain.
#[test]
fn a_column_that_may_be_of_the_enum_keeps_no_type() {
    for engine in [Engine::MySql, Engine::Sqlite] {
        let migrations = [
            incremental("1", || orders(&LATER)),
            opaque("2", MigrationKind::Incremental),
            snapshot("2", orders_in_sql(engine)),
            incremental("3", || Plan::new().drop_type(STATUS, TypeKind::Enum)),
        ];

        catalog(&migrations)
            .fold(engine, &mut Vec::new())
            .expect("the engine runs nothing");
    }
}
