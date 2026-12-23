//! What a database takes from the catalog that migrated it: the enums its
//! plans declare.

use rupa_migrate::{DatabaseColumn, DatabaseColumnType, DatabaseSchema, Engine};

use super::history::{Step, catalog, create, extend, first, planned, second};
use super::*;

fn labels() -> Vec<String> {
    ["new", "open", "done"].map(str::to_owned).to_vec()
}

/// The `orders` and `invoices` tables of `engine`, whose columns of the
/// enum have the types `one` and `set`.
fn database(engine: Engine, one: &DatabaseColumnType, set: &DatabaseColumnType) -> DatabaseSchema {
    let column = |name: &str, declared: &str, ty: &DatabaseColumnType| {
        let mut column = DatabaseColumn::new(name, declared, ty.clone());

        column.nullable = false;

        column
    };
    let mut schema = DatabaseSchema::new(engine);

    schema.tables = vec![
        table(
            "invoices",
            vec![identity(), column("status", "status", one)],
            &["id"],
        ),
        table(
            "orders",
            vec![
                identity(),
                column("status", "status", one),
                column("seen", "bit(64)", set),
            ],
            &["id"],
        ),
    ];

    schema
}

fn generate_with_attributes(schema: DatabaseSchema) -> String {
    let steps: [Step; 2] = [planned(first(), create), planned(second(), extend)];

    Migrations::from_database("primary", schema)
        .attributes_from(&catalog(&steps))
        .generate()
        .expect("generates")
}

#[test]
fn sqlite_columns_get_the_enum_their_plans_declare() {
    let text = DatabaseColumnType::Known(ColumnType::VarChar(256));
    let integer = DatabaseColumnType::Known(ColumnType::BigInt);
    let source = generate_with_attributes(database(Engine::Sqlite, &text, &integer));

    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert!(
        source.contains("pub status: Status,")
            && source.contains("::enumset::EnumSet<Status>")
            && source.contains("New = 2,"),
        "{source}"
    );
}

#[test]
fn mysql_columns_share_the_enum_their_plans_declare() {
    let one = DatabaseColumnType::Enum(labels());
    let set = DatabaseColumnType::Set(labels());
    let source = generate_with_attributes(database(Engine::MySql, &one, &set));

    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert!(
        source.contains("pub enum Status {") && source.contains("New = 2,"),
        "{source}"
    );
}

#[test]
fn postgres_set_columns_get_the_enum_of_their_type() {
    let one = DatabaseColumnType::Named {
        schema: None,
        name: "status".to_owned(),
    };
    let mut schema = database(Engine::Postgres, &one, &DatabaseColumnType::Unknown);

    schema.types = vec![enum_type("status", &["new", "open", "done"])];

    let source = generate_with_attributes(schema);

    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert!(
        source.contains("name = \"status\"")
            && source.contains("::enumset::EnumSet<Status>")
            && source.contains("Open = 0,"),
        "{source}"
    );
}

#[test]
fn a_column_the_database_no_longer_has_is_a_warning() {
    let mut schema = DatabaseSchema::new(Engine::Sqlite);

    schema.tables = vec![table("orders", vec![identity()], &["id"])];

    let steps = [planned(first(), create)];
    let generated = Migrations::from_database("primary", schema).attributes_from(&catalog(&steps));

    assert_eq!(generated.warnings().len(), 2, "{:?}", generated.warnings());
    assert!(
        generated.warnings()[0].contains("`orders.status`"),
        "{:?}",
        generated.warnings()
    );
}

#[test]
fn a_set_label_the_plans_lack_is_a_warning_and_keeps_the_positions() {
    let one = DatabaseColumnType::Named {
        schema: None,
        name: "status".to_owned(),
    };
    let mut schema = database(Engine::Postgres, &one, &DatabaseColumnType::Unknown);

    schema.types = vec![enum_type("status", &["new", "open", "done", "gone"])];

    let steps: [Step; 2] = [planned(first(), create), planned(second(), extend)];
    let generated = Migrations::from_database("primary", schema).attributes_from(&catalog(&steps));
    let source = generated.generate().expect("generates");

    assert!(
        generated.warnings().len() == 1 && generated.warnings()[0].contains("`orders.seen`"),
        "{:?}",
        generated.warnings()
    );
    assert!(
        source.contains("New = 0,") && source.contains("Gone = 3,"),
        "{source}"
    );
}
