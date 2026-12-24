//! What a database takes from the catalog that migrated it: the enums its
//! plans declare.

use rupa_migrate::{DatabaseColumn, DatabaseColumnType, DatabaseSchema, Engine};

use super::history::{catalog, create, create_shipments, enum_steps, first, planned};
use super::warning::Warning;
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

/// The same database on PostgreSQL, whose type `status` has `labels`.
pub(super) fn postgres(labels: &[&str]) -> DatabaseSchema {
    let one = DatabaseColumnType::Named {
        schema: None,
        name: "status".to_owned(),
    };
    let mut schema = database(Engine::Postgres, &one, &DatabaseColumnType::Unknown);

    schema.types = vec![enum_type("status", labels)];

    schema
}

/// The same database on SQLite.
pub(super) fn sqlite() -> DatabaseSchema {
    let text = DatabaseColumnType::Known(ColumnType::VarChar(256));
    let integer = DatabaseColumnType::Known(ColumnType::BigInt);

    database(Engine::Sqlite, &text, &integer)
}

/// `schema` with the enums [`enum_steps`] declare.
fn with_attributes(schema: DatabaseSchema) -> DatabaseMigrations {
    Migrations::from_database("primary", schema).attributes_from(&catalog(&enum_steps()))
}

fn generate_with_attributes(schema: DatabaseSchema) -> String {
    with_attributes(schema)
        .generate(&mut Vec::new())
        .expect("generates")
}

#[test]
fn sqlite_columns_get_the_enum_their_plans_declare() {
    let source = generate_with_attributes(sqlite());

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
fn a_mysql_column_with_other_labels_keeps_an_enum_of_its_own() {
    let one = DatabaseColumnType::Enum(labels());
    let set = DatabaseColumnType::Set(labels());
    let mut schema = database(Engine::MySql, &one, &set);
    let orders = &mut schema.tables[1];

    orders.columns[1].ty = DatabaseColumnType::Enum(strings(&["open", "done", "x"]));

    let generated = with_attributes(schema);
    let source = generated.generate(&mut Vec::new()).expect("generates");

    assert_eq!(
        generated.warnings(),
        [Warning::LabelsDiffer {
            column: "orders.status".to_owned(),
            enumeration: "status".to_owned(),
        }]
    );
    assert!(source.contains("pub enum OrdersStatus {"), "{source}");
}

#[test]
fn postgres_set_columns_get_the_enum_of_their_type() {
    let source = generate_with_attributes(postgres(&["new", "open", "done"]));

    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert!(
        source.contains("name = \"status\"")
            && source.contains("::enumset::EnumSet<Status>")
            && source.contains("Open = 0,"),
        "{source}"
    );
}

#[test]
fn options_for_a_postgres_type_claim_its_sets_too() {
    let options =
        SchemaOptions::new(Engine::Postgres).enumeration("State", EnumOptions::new().of("status"));
    let source = with_attributes(postgres(&["new", "open", "done"]))
        .schema(options)
        .generate(&mut Vec::new())
        .expect("generates");

    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert!(
        source.contains("pub status: State,") && source.contains("::enumset::EnumSet<State>"),
        "{source}"
    );
}

#[test]
fn options_can_give_a_set_of_a_postgres_type_an_enum_of_its_own() {
    let options = SchemaOptions::new(Engine::Postgres)
        .enumeration("State", EnumOptions::new().of("status"))
        .enumeration("Seen", EnumOptions::new().of("orders.seen"));
    let source = with_attributes(postgres(&["new", "open", "done"]))
        .schema(options)
        .generate(&mut Vec::new())
        .expect("no column is named twice");

    assert!(
        source.contains("pub status: State,") && source.contains("::enumset::EnumSet<Seen>"),
        "{source}"
    );
}

#[test]
fn a_column_the_database_no_longer_has_is_a_warning() {
    let mut schema = DatabaseSchema::new(Engine::Sqlite);

    schema.tables = vec![table("orders", vec![identity()], &["id"])];

    let steps = [planned(first(), create)];
    let generated = Migrations::from_database("primary", schema).attributes_from(&catalog(&steps));
    let gone = |column: &str| Warning::Gone {
        column: column.to_owned(),
        enumeration: "status".to_owned(),
    };

    assert_eq!(
        generated.warnings(),
        [gone("orders.status"), gone("orders.seen")]
    );
}

#[test]
fn a_column_of_another_type_is_a_warning_and_keeps_it() {
    let mut schema = sqlite();

    schema.tables[1].columns[1] = column("status", "REAL", ColumnType::Double);

    let generated = with_attributes(schema);
    let source = generated.generate(&mut Vec::new()).expect("generates");

    assert_eq!(
        generated.warnings(),
        [Warning::OtherType {
            column: "orders.status".to_owned(),
            declared: "REAL".to_owned(),
            enumeration: "status".to_owned(),
        }]
    );
    assert!(source.contains("pub status: f64,"), "{source}");
}

#[test]
fn a_name_in_another_case_is_found_but_on_postgres() {
    let renamed = |mut schema: DatabaseSchema| {
        schema.tables[1].name = "Orders".to_owned();
        schema.tables[1].columns[2].name = "Seen".to_owned();

        with_attributes(schema)
    };
    let found = renamed(sqlite());
    let source = found.generate(&mut Vec::new()).expect("generates");

    assert_eq!(found.warnings(), []);
    assert_eq!(source.matches("pub enum ").count(), 1, "{source}");
    assert_eq!(
        renamed(postgres(&["new", "open", "done"])).warnings().len(),
        2
    );
}

#[test]
fn a_database_of_several_catalogs_takes_the_enums_of_each() {
    let other = [planned(first(), create_shipments)];
    let mut schema = sqlite();

    schema.tables.push(table(
        "shipments",
        vec![identity(), column("carried", "INTEGER", ColumnType::BigInt)],
        &["id"],
    ));

    let source = with_attributes(schema)
        .attributes_from(&catalog(&other))
        .generate(&mut Vec::new())
        .expect("generates");

    assert_eq!(source.matches("pub enum ").count(), 2, "{source}");
    assert!(
        source.contains("::enumset::EnumSet<Status>")
            && source.contains("::enumset::EnumSet<Carrier>")
            && source.contains("New = 2,")
            && source.contains("Post = 1,"),
        "{source}"
    );
}

#[test]
fn a_set_label_the_plans_lack_is_refused() {
    let generate = |options: SchemaOptions| {
        with_attributes(postgres(&["new", "open", "done", "gone"]))
            .schema(options)
            .generate(&mut Vec::new())
    };
    let options = SchemaOptions::new(Engine::Postgres);
    let existing = EnumOptions::new().existing().of("status");
    let error = generate(options.clone()).expect_err("its bit is unknown");

    assert!(
        matches!(
            &error,
            Error::Schema(SchemaError::UntoldBits { label, .. }) if label == "gone"
        ),
        "{error}"
    );
    generate(options.enumeration("crate::Status", existing))
        .expect("the application's enum knows its bits");
}
