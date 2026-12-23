//! The bits of the variants of generated enums: those that stored sets of the
//! enum keep, whichever migrations tell them, or none at all.

use rupa::EnumValue as _;
use rupa::core::custom::{CustomType, TypeName};
use rupa_migrate::schema::{ColumnDef, Table, TypeChange, TypeKind, TypeRef};
use rupa_migrate::{Engine, Plan, SchemaEffect};

use super::history::{
    Status, Step, add_new, catalog, create, extend, first, from_catalog, planned, scripted, second,
    second_snapshot, third,
};
use super::warning::Warning;
use super::*;

/// The engines that store the bits of a set.
const STORED: [Engine; 2] = [Engine::Postgres, Engine::Sqlite];

/// The application's enum after [`extend`], with the bits its rows have.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(name = "status", rename_all = "lowercase")]
enum Said {
    New = 2,
    Open = 0,
    Done = 1,
}

/// The same enum without them, so that every variant has another bit.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(name = "status", rename_all = "lowercase")]
enum Moved {
    New,
    Open,
    Done,
}

/// An enum without a name.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(rename_all = "lowercase")]
enum Unnamed {
    New = 2,
    Open = 0,
    Done = 1,
}

/// The labels alone, as a snapshot written by hand lists them.
static LISTED: CustomType = CustomType::enumeration(&["new", "open", "done"]).named(TypeName::new(
    None,
    "status",
    r#""status""#,
));

static SAID_SET: CustomType = CustomType::set(Said::TYPE);

static MOVED_SET: CustomType = CustomType::set(Moved::TYPE);

static UNNAMED_SET: CustomType = CustomType::set(Unnamed::TYPE);

static WATCHED_SET: CustomType = CustomType::set(Status::TYPE);

static LISTED_SET: CustomType = CustomType::set(&LISTED);

/// `orders (id, status, seen)` of the enum `ty` and `set`, a set of it.
fn orders(ty: &'static CustomType, set: &'static CustomType) -> Table {
    Table::named("orders")
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("status", ColumnType::Custom(ty)))
        .column(ColumnDef::new("seen", ColumnType::Custom(set)))
        .primary_key(["id"])
}

fn said() -> Plan {
    Plan::new()
        .create_type(Said::TYPE)
        .create_table(orders(Said::TYPE, &SAID_SET))
}

fn moved() -> Plan {
    Plan::new()
        .create_type(Moved::TYPE)
        .create_table(orders(Moved::TYPE, &MOVED_SET))
}

fn listed() -> Plan {
    Plan::new()
        .create_type(&LISTED)
        .create_table(orders(&LISTED, &LISTED_SET))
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

/// The types of the database `steps` leave on `engine`, which takes their
/// enums.
fn from_database(steps: &[Step], engine: Engine) -> Result<String, Error> {
    let schema = match engine {
        Engine::Postgres => attributes::postgres(&["new", "open", "done"]),
        _ => attributes::sqlite(),
    };

    Migrations::from_database("primary", schema)
        .attributes_from(&catalog(steps))
        .generate(&mut Vec::new())
}

/// The types of `steps` for `engine`, from the catalog and from the database.
fn both(steps: &[Step], engine: Engine) -> [Result<String, Error>; 2] {
    [
        from_catalog(steps, SchemaOptions::new(engine)),
        from_database(steps, engine),
    ]
}

/// The types of `steps` on each engine that stores bits.
fn each(steps: &[Step]) -> impl Iterator<Item = Result<String, Error>> {
    STORED.into_iter().flat_map(|engine| both(steps, engine))
}

/// Checks that the types of `steps` keep the bits of the rows.
fn assert_kept(steps: &[Step]) {
    for source in each(steps) {
        let source = source.expect("the bits are known");

        assert!(
            source.contains("New = 2,")
                && source.contains("Open = 0,")
                && source.contains("Done = 1,"),
            "{source}"
        );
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

/// A set of `status`, which PostgreSQL keeps when the type is dropped.
fn seen(table: &'static str, set: &'static CustomType) -> Table {
    Table::named(table).column(ColumnDef::new("seen", ColumnType::Custom(set)))
}

fn watch() -> Plan {
    Plan::new()
        .create_type(Status::TYPE)
        .create_table(seen("orders", &WATCHED_SET))
}

fn drop_status() -> Plan {
    Plan::new().drop_type(TypeRef::named("status"), TypeKind::Enum)
}

#[test]
fn an_enum_that_takes_a_dropped_name_does_not_read_its_sets_in_silence() {
    let moved = || drop_status().create_type(&LISTED);
    let kept = || drop_status().create_type(Said::TYPE);

    for error in both(
        &[planned(first(), watch), planned(second(), moved)],
        Engine::Postgres,
    ) {
        let error = error.expect_err("rows have other bits");

        assert!(
            matches!(error, Error::Schema(SchemaError::ContradictedBits { .. })),
            "{error}"
        );
    }

    for source in both(
        &[planned(first(), watch), planned(second(), kept)],
        Engine::Postgres,
    ) {
        let source = source.expect("the enum says the bits of the rows");

        assert!(
            source.contains("New = 2,") && source.contains("Open = 0,"),
            "{source}"
        );
    }
}

#[test]
fn an_enum_after_a_snapshot_tells_the_bits_nothing_before_it_does() {
    let later = || Plan::new().create_table(seen("shipped", &SAID_SET));

    assert_kept(&[
        scripted(first(), SchemaEffect::Analyzed),
        planned(second_snapshot(), listed),
        planned(third(), later),
    ]);
}

#[test]
fn a_snapshot_tells_the_order_where_all_it_covers_changes_no_type() {
    let steps = |effect| {
        [
            scripted(first(), effect),
            planned(second_snapshot(), listed),
        ]
    };

    for source in each(&steps(SchemaEffect::None)) {
        let source = source.expect("the order of the snapshot counts");

        assert!(
            source.contains("New = 0,") || source.contains("    New,"),
            "{source}"
        );
    }

    for error in each(&steps(SchemaEffect::Analyzed)) {
        let error = error.expect_err("the script may have added labels");

        assert!(
            matches!(error, Error::Schema(SchemaError::UntoldBits { .. })),
            "{error}"
        );
    }
}
