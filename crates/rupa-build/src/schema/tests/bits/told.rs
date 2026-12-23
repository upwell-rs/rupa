//! The bits the migrations tell, by the enums their plans name and by the
//! snapshots over them, and those that nothing tells.

use rupa_migrate::schema::TypeChange;

use super::super::history::{add_new, extend};
use super::super::warning::Warning;
use super::*;

/// An enum without a name.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(rename_all = "lowercase")]
enum Unnamed {
    New = 2,
    Open = 0,
    Done = 1,
}

static UNNAMED_SET: CustomType = CustomType::set(Unnamed::TYPE);

fn moved() -> Plan {
    Plan::new()
        .create_type(Moved::TYPE)
        .create_table(orders(Moved::TYPE, &MOVED_SET))
}

fn unnamed() -> Plan {
    Plan::new().create_table(orders(Unnamed::TYPE, &UNNAMED_SET))
}

/// [`create`] and [`extend`], and `snapshot`, which stands for them.
fn squashed(snapshot: fn() -> Plan) -> [Step; 3] {
    [
        planned(first(), create),
        planned(second(), extend),
        planned(second_snapshot(), snapshot),
    ]
}

/// A snapshot in SQL, which on SQLite and MySQL names no enum.
fn in_sql(engine: Engine) -> fn() -> Plan {
    match engine {
        Engine::MySql => || {
            Plan::new().sql(
                "CREATE TABLE orders (
                     id BIGINT PRIMARY KEY,
                     status ENUM('new', 'open', 'done') NOT NULL,
                     seen SET('new', 'open', 'done') NOT NULL
                 )",
            )
        },
        _ => || {
            Plan::new().sql(
                "CREATE TABLE orders (
                     id INTEGER PRIMARY KEY,
                     status VARCHAR(256) NOT NULL,
                     seen INTEGER NOT NULL
                 )",
            )
        },
    }
}

#[test]
fn the_discriminants_of_the_enum_a_plan_names_are_kept() {
    assert_kept(&[planned(first(), said)]);
}

#[test]
fn a_snapshot_keeps_the_bits_of_the_migrations_it_covers() {
    assert_kept(&squashed(listed));
    assert_kept(&squashed(said));
}

/// A plan after the snapshot can change the enum, which only the plans it
/// covers name.
#[test]
fn a_snapshot_in_sql_keeps_the_enum_of_the_plans_it_covers() {
    let rename = || {
        Plan::new().alter_type(
            TypeRef::named("status"),
            TypeChange::RenameValue {
                from: "open",
                to: "started",
            },
        )
    };

    for engine in [Engine::MySql, Engine::Sqlite] {
        let steps = [
            planned(first(), create),
            planned(second(), add_new),
            planned(second_snapshot(), in_sql(engine)),
            planned(third(), rename),
        ];
        let source = from_catalog(&steps, SchemaOptions::new(engine)).expect("the enum is known");

        assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
        assert!(
            source.contains("pub status: Status,")
                && source.contains("::enumset::EnumSet<Status>")
                && source.contains("New = 2,")
                && source.contains("Started = 0,"),
            "{engine:?}: {source}"
        );
    }
}

#[test]
fn an_enum_without_a_name_keeps_its_discriminants() {
    for engine in STORED {
        let source = from_catalog(&[planned(first(), unnamed)], SchemaOptions::new(engine))
            .expect("generates");
        let seen = source
            .split("pub enum OrdersSeen {")
            .nth(1)
            .expect("the enum of the set");

        assert!(
            seen.contains("New = 2,") && seen.contains("Open = 0,"),
            "{source}"
        );
    }
}

/// PostgreSQL has no type to name either, and nothing is said of MySQL.
#[test]
fn an_enum_without_a_name_is_documented_by_its_columns() {
    let shared = EnumOptions::new().of("orders.status").of("orders.seen");

    for engine in STORED {
        let steps = [planned(first(), unnamed)];
        let options = SchemaOptions::new(engine);
        let own = from_catalog(&steps, options.clone()).expect("generates");
        let one =
            from_catalog(&steps, options.enumeration("Status", shared.clone())).expect("generates");

        assert!(
            own.contains("The labels of the column `orders.status`.")
                && own.contains("The labels of the column `orders.seen`."),
            "{engine:?}: {own}"
        );
        assert!(
            one.contains("The labels of the columns `orders."),
            "{engine:?}: {one}"
        );
    }
}

#[test]
fn bits_the_migrations_contradict_are_refused_where_a_set_stores_them() {
    let steps = squashed(moved);
    let mut warnings = Vec::new();

    for error in each(&steps) {
        let error = error.expect_err("the stored bits are not known");

        assert!(
            matches!(error, Error::Schema(SchemaError::ContradictedBits { .. })),
            "{error}"
        );
    }

    Migrations::from_catalog(&catalog(&steps))
        .schema(SchemaOptions::new(Engine::MySql))
        .generate(&mut warnings)
        .expect("MySQL stores labels");

    assert!(
        matches!(warnings.as_slice(), [Warning::ContradictedBits { .. }]),
        "{warnings:?}"
    );
}

#[test]
fn a_bit_no_migration_tells_is_refused_where_a_set_stores_it() {
    let steps = [planned(first(), create), planned(second_snapshot(), listed)];

    for error in each(&steps) {
        let error = error.expect_err("the bit of `new` is not known");

        assert!(
            matches!(
                &error,
                Error::Schema(SchemaError::UntoldBits { label, .. }) if label == "new"
            ),
            "{error}"
        );
    }
}

#[test]
fn sets_of_other_bits_share_an_enum_only_where_labels_are_stored() {
    static POSITIONS: CustomType = CustomType::enumeration(&["new", "open", "done"]);
    static SET: CustomType = CustomType::set(&POSITIONS);

    let other = || Plan::new().create_table(seen("shipped", &SET));
    let steps = [planned(first(), said), planned(second(), other)];
    let shared = |engine| {
        let sets = EnumOptions::new().of("orders.seen").of("shipped.seen");

        from_catalog(&steps, SchemaOptions::new(engine).enumeration("Seen", sets))
    };

    shared(Engine::MySql).expect("MySQL stores labels");

    for engine in STORED {
        let error = shared(engine).expect_err("one enum can't read both");

        assert!(
            matches!(
                &error,
                Error::Schema(SchemaError::SetBits { first, second, .. })
                    if first == "orders.seen" && second == "shipped.seen"
            ),
            "{error}"
        );
    }
}
