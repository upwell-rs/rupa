//! The bits of the variants of generated enums: those that stored sets of the
//! enum keep, whichever migrations tell them, or none at all.

use rupa::EnumValue as _;
use rupa::core::custom::{CustomType, TypeName};
use rupa_migrate::schema::{ColumnDef, Table, TypeRef};
use rupa_migrate::{Engine, Plan};

use super::history::{
    Step, catalog, create, first, from_catalog, planned, second, second_snapshot, third,
};
use super::*;

mod replaced;
mod told;

/// The engines that store the bits of a set.
const STORED: [Engine; 2] = [Engine::Postgres, Engine::Sqlite];

/// The application's enum after
/// [`extend`](super::history::extend), with the bits its rows have.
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

/// The labels alone, as a snapshot written by hand lists them.
static LISTED: CustomType = CustomType::enumeration(&["new", "open", "done"]).named(TypeName::new(
    None,
    "status",
    r#""status""#,
));

static SAID_SET: CustomType = CustomType::set(Said::TYPE);

static MOVED_SET: CustomType = CustomType::set(Moved::TYPE);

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

fn listed() -> Plan {
    Plan::new()
        .create_type(&LISTED)
        .create_table(orders(&LISTED, &LISTED_SET))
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

/// A set of `status`, which PostgreSQL keeps when the type is dropped.
fn seen(table: &'static str, set: &'static CustomType) -> Table {
    Table::named(table).column(ColumnDef::new("seen", ColumnType::Custom(set)))
}
