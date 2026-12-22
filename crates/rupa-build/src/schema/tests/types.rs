//! Enums, composites, arrays, domains and sets in generated source.

use super::*;
use crate::schema::{CompositeOptions, EnumOptions};

/// A PostgreSQL schema whose types are shared, nested, in arrays, in
/// another schema, unused, behind a domain, and the application's.
pub(super) fn postgres_types() -> DatabaseSchema {
    let mut schema = postgres(vec![people(), visits()]);
    let mut mood = enum_type("mood", &["happy", "in_progress", "very sad"]);
    let mut status = enum_type("status", &["New", "InProgress"]);
    let mut priority = enum_type("priority", &["low", "high"]);
    let mut email = DatabaseType::new(
        "email",
        DatabaseTypeKind::Domain(Box::new(column("email", "text", ColumnType::Text))),
    );

    mood.comment = Some("How someone *feels*.".to_owned());
    status.schema = Some("sales".to_owned());
    priority.schema = Some("sales".to_owned());
    email.comment = Some("An address with an `@`.".to_owned());
    schema.types = vec![
        address(),
        email,
        enum_type("grade", &["Low Value", "high.value"]),
        mood,
        shipment(),
        priority,
        status,
    ];

    schema
}

/// `address`: text, a renamed attribute, an enum and an array.
fn address() -> DatabaseType {
    composite_type(
        "address",
        vec![
            nullable("street", "text", ColumnType::Text),
            nullable("zip code", "character varying(10)", ColumnType::VarChar(10)),
            of_type("mood", None, "mood"),
            DatabaseColumn::new(
                "lines",
                "text[]",
                array_of(DatabaseColumnType::Known(ColumnType::Text)),
            ),
        ],
    )
}

/// `shipment`: a nested composite and an array of composites.
fn shipment() -> DatabaseType {
    let mut stops = of_type("stops", None, "address");

    stops.declared = "address[]".to_owned();
    stops.ty = array_of(named(None, "address"));

    composite_type("shipment", vec![of_type("origin", None, "address"), stops])
}

/// `people`, with two columns of a type rupa has none for.
fn people() -> DatabaseTable {
    let mut moods = of_type("moods", None, "mood");

    moods.declared = "mood[]".to_owned();
    moods.ty = array_of(named(None, "mood"));

    table(
        "people",
        vec![
            identity(),
            required(of_type("mood", None, "mood")),
            moods,
            of_type("home", None, "address"),
            required(of_type("email", None, "email")),
            required(of_type("priority", Some("sales"), "priority")),
            DatabaseColumn::new("search", "tsvector", DatabaseColumnType::Unknown),
            required(DatabaseColumn::new(
                "legacy",
                "tsvector",
                DatabaseColumnType::Unknown,
            )),
        ],
        &["id"],
    )
}

/// `visits`, which uses `mood` too.
fn visits() -> DatabaseTable {
    let mut shipments = of_type("shipments", None, "shipment");

    shipments.declared = "shipment[]".to_owned();
    shipments.ty = array_of(named(None, "shipment"));

    table(
        "visits",
        vec![
            column("id", "bigint", ColumnType::BigInt),
            of_type("mood", None, "mood"),
            required(of_type("status", Some("sales"), "status")),
            required(shipments),
        ],
        &["id"],
    )
}

/// The options of [`postgres_types`]: the columns of no Rust type
/// skipped, `sales.priority` the application's enum, and `sales.status`
/// renamed with a variant of its own.
pub(super) fn postgres_options() -> SchemaOptions {
    SchemaOptions::new(Engine::Postgres)
        .table(
            "people",
            TableOptions::new()
                .column("search", ColumnOptions::new().skip())
                .column("legacy", ColumnOptions::new().skip()),
        )
        .enumeration(
            "crate::Priority",
            EnumOptions::new().existing().of("sales.priority"),
        )
        .enumeration(
            "Status",
            EnumOptions::new()
                .of("sales.status")
                .variant("InProgress", "Doing")
                .derive("::std::cmp::PartialOrd")
                .derive("Hash"),
        )
        .composite(
            "shipment",
            CompositeOptions::new()
                .derive("PartialEq")
                .attribute("#[must_use]"),
        )
}

/// One enum per type, shared by every column; composites with every
/// field an `Option`; arrays of both; a domain as its base type; labels
/// that fit a casing fully, all but one, or not at all; skipped columns.
#[test]
fn postgres_types_become_shared_enums_and_structs() {
    crate::golden::check(
        "schema_types",
        &source(&postgres_types(), &postgres_options()),
    );
}

/// MySQL `ENUM` and `SET` columns, the second set with a label added
/// before the others.
pub(super) fn mysql_types() -> DatabaseSchema {
    let mut orders = table(
        "orders",
        vec![
            identity(),
            required(labelled("status", "enum", &["new", "in progress", "done"])),
            labelled("flags", "set", &["express", "urgent", "gift"]),
            labelled("previous", "enum", &["new", "in progress", "done"]),
        ],
        &["id"],
    );
    let invoices = table(
        "invoices",
        vec![
            identity(),
            required(labelled("status", "enum", &["done", "new", "in progress"])),
            required(labelled("tags", "set", &["express", "urgent", "gift"])),
            labelled("kind", "enum", &["a", "b"]),
        ],
        &["id"],
    );

    orders.comment = Some("Orders of a shop.".to_owned());

    mysql(vec![invoices, orders])
}

/// Each MySQL column gets its own enum unless options share one between
/// columns of the same labels, reordered unless a set is among them.
#[test]
fn mysql_enum_and_set_columns_get_an_enum_each_or_share_one() {
    let options = SchemaOptions::new(Engine::MySql)
        .enumeration(
            "Status",
            EnumOptions::new().of("orders.status").of("invoices.status"),
        )
        .enumeration(
            "Flag",
            EnumOptions::new().of("orders.flags").of("invoices.tags"),
        );

    crate::golden::check("schema_mysql_types", &source(&mysql_types(), &options));
}
