//! Generated source, pinned in tests/generated/.

use super::*;

/// Every column type rupa has, nullable or not, with comments and each way
/// a database supplies a value.
#[test]
fn columns_get_their_types_comments_and_generated_markers() {
    let schema = postgres(vec![all_types(), files(), commented_notes(), odd()]);

    crate::golden::check(
        "schema_columns",
        &source(&schema, &SchemaOptions::new(Engine::Postgres)),
    );
}

/// `notes`, with comments that try to open code blocks, quotes, lists and
/// raw HTML in the docs, and indexes on a column and an expression.
fn commented_notes() -> DatabaseTable {
    let mut notes = table(
        "notes",
        vec![
            identity(),
            column("title", "character varying(200)", ColumnType::VarChar(200)),
            nullable("body", "text", ColumnType::Text),
            supplied(
                column(
                    "created_at",
                    "timestamp with time zone",
                    ColumnType::TimestampTz,
                ),
                Supplied::Default,
            ),
            supplied(
                nullable("word_count", "integer", ColumnType::Int),
                Supplied::Computed,
            ),
        ],
        &["id"],
    );
    let mut index = DatabaseIndex::new(
        "notes_title_lower",
        vec![DatabaseIndexPart::Expression(
            "lower((title)::text)".to_owned(),
        )],
    );

    notes.comment = Some(
        [
            "Notes users write.",
            "One per \"author\", kept in C:\\notes.",
            "    indented",
            "```rust",
            "panic!(\"run me\")",
            "```",
            "> ```",
            "> panic!()",
            "> ```",
            ">     panic!()",
            "- code",
            "",
            "      panic!()",
            "1. first\r<script>alert(1)</script>\r\n<img src=x onerror=alert(1)>",
        ]
        .join("\n"),
    );
    notes.columns[1].comment = Some("The title,\nshown in lists.".to_owned());
    index.predicate = Some("(body IS NOT NULL)".to_owned());
    notes.indexes = vec![
        DatabaseIndex::new(
            "notes_body",
            vec![DatabaseIndexPart::Column("body".to_owned())],
        ),
        index,
    ];

    notes
}

/// Every column type rupa has, nullable or not.
fn all_types() -> DatabaseTable {
    table(
        "all_types",
        vec![
            column("id", "integer", ColumnType::Int),
            column("flag", "boolean", ColumnType::Bool),
            column("small", "smallint", ColumnType::SmallInt),
            nullable("big", "bigint", ColumnType::BigInt),
            column("single", "real", ColumnType::Real),
            column("double", "double precision", ColumnType::Double),
            nullable(
                "amount",
                "numeric(10,2)",
                ColumnType::Decimal {
                    precision: 10,
                    scale: 2,
                },
            ),
            column("code", "varchar(8)", ColumnType::VarChar(8)),
            nullable("data", "bytea", ColumnType::Bytes),
            column("digest", "varbinary(32)", ColumnType::VarBinary(32)),
            column("hash", "binary(16)", ColumnType::Binary(16)),
            column("external", "uuid", ColumnType::Uuid),
            column("day", "date", ColumnType::Date),
            column("at", "time without time zone", ColumnType::Time),
            column(
                "local",
                "timestamp without time zone",
                ColumnType::Timestamp,
            ),
            nullable("prefs", "jsonb", ColumnType::Json),
            DatabaseColumn::new(
                "labels",
                "text[]",
                DatabaseColumnType::Array(Box::new(DatabaseColumnType::Known(ColumnType::Text))),
            ),
        ],
        &["id"],
    )
}

fn files() -> DatabaseTable {
    table(
        "files",
        vec![
            identity(),
            column("name", "text", ColumnType::Text),
            column("body", "bytea", ColumnType::Bytes),
        ],
        &["id"],
    )
}

/// Names with quotes, backslashes, backticks and line breaks.
fn odd() -> DatabaseTable {
    let mut odd = table(
        "odd \"name\\",
        vec![
            column("id", "integer", ColumnType::Int),
            nullable("quoted\"col", "text", ColumnType::Text),
            nullable("back`tick", "text", ColumnType::Text),
            nullable("`edge``", "text\n```\npanic!()\n```", ColumnType::Text),
        ],
        &["id"],
    );

    odd.indexes = vec![DatabaseIndex::new(
        "odd `index`\n> ```",
        vec![DatabaseIndexPart::Column("back`tick".to_owned())],
    )];

    odd
}

/// Composite, self-referencing and unique keys, and foreign keys that are
/// only documented.
#[test]
fn keys_become_references_where_an_entity_can_hold_them() {
    let schema = postgres(vec![categories(), order_lines(), orders(), products()]);

    crate::golden::check(
        "schema_keys",
        &source(&schema, &SchemaOptions::new(Engine::Postgres)),
    );
}

/// Orders keyed by `(number, region)`, against the order of their columns,
/// with a named unique key, one that repeats the primary key and a unique
/// index.
fn orders() -> DatabaseTable {
    let mut orders = table(
        "orders",
        vec![
            column("region", "integer", ColumnType::Int),
            column("number", "bigint", ColumnType::BigInt),
            column("code", "text", ColumnType::Text),
            column("reference", "text", ColumnType::Text),
        ],
        &["number", "region"],
    );
    let mut unique = DatabaseUnique::new(strings(&["code"]));
    let mut reference = DatabaseIndex::new(
        "orders_reference",
        vec![
            DatabaseIndexPart::Column("region".to_owned()),
            DatabaseIndexPart::Column("reference".to_owned()),
        ],
    );

    unique.name = Some("orders_code_key".to_owned());
    reference.unique = true;
    orders.uniques = vec![unique, DatabaseUnique::new(strings(&["number", "region"]))];
    orders.indexes = vec![reference];

    orders
}

/// Lines of an order, whose key onto `orders` lists its columns in neither
/// the order of the orders' primary key nor of their columns.
fn order_lines() -> DatabaseTable {
    let mut lines = table(
        "order_lines",
        vec![
            column("region", "integer", ColumnType::Int),
            column("number", "bigint", ColumnType::BigInt),
            column("line", "integer", ColumnType::Int),
            nullable("product_id", "bigint", ColumnType::BigInt),
            nullable("legacy_product", "integer", ColumnType::Int),
            nullable("code", "text", ColumnType::Text),
        ],
        &["region", "number", "line"],
    );
    let mut cascade = foreign_key(&["number", "region"], "orders", &["number", "region"]);

    cascade.on_delete = DatabaseReferentialAction::Cascade;
    lines.foreign_keys = vec![
        cascade,
        foreign_key(&["product_id"], "products", &["id"]),
        foreign_key(&["legacy_product"], "products", &["id"]),
        foreign_key(&["code"], "orders", &["code"]),
    ];

    lines
}

/// Products with a unique key and a partial unique index.
fn products() -> DatabaseTable {
    let mut products = table(
        "products",
        vec![
            column("id", "bigint", ColumnType::BigInt),
            column("sku", "text", ColumnType::Text),
        ],
        &["id"],
    );
    let mut partial = DatabaseIndex::new(
        "products_sku_live",
        vec![DatabaseIndexPart::Column("sku".to_owned())],
    );

    partial.unique = true;
    partial.predicate = Some("(sku <> '')".to_owned());
    products.uniques = vec![DatabaseUnique::new(strings(&["sku"]))];
    products.indexes = vec![partial];

    products
}

/// Categories with two keys onto themselves.
fn categories() -> DatabaseTable {
    let mut categories = table(
        "categories",
        vec![
            identity(),
            nullable("parent_id", "bigint", ColumnType::BigInt),
            nullable("parent", "bigint", ColumnType::BigInt),
        ],
        &["id"],
    );

    categories.foreign_keys = vec![
        foreign_key(&["parent_id"], "categories", &["id"]),
        foreign_key(&["parent"], "categories", &["id"]),
    ];

    categories
}

/// Tables without a primary key, or with one wider than an entity's,
/// become `table!` markers.
#[test]
fn tables_without_an_entity_key_become_markers() {
    let mut log = table(
        "audit_log",
        vec![
            supplied(
                column("at", "timestamp with time zone", ColumnType::TimestampTz),
                Supplied::Default,
            ),
            nullable("note_id", "bigint", ColumnType::BigInt),
            nullable("entry", "jsonb", ColumnType::Json),
        ],
        &[],
    );
    let mut wide = table(
        "wide",
        (1..=5)
            .map(|n| column(&format!("k{n}"), "integer", ColumnType::Int))
            .collect(),
        &["k1", "k2", "k3", "k4", "k5"],
    );
    let notes = table("notes", vec![identity()], &["id"]);

    log.comment = Some("Every change.".to_owned());
    log.foreign_keys = vec![foreign_key(&["note_id"], "notes", &["id"])];
    wide.schema = Some("archive".to_owned());

    crate::golden::check(
        "schema_markers",
        &source(
            &postgres(vec![log, notes, wide]),
            &SchemaOptions::new(Engine::Postgres),
        ),
    );
}

/// Options set names, types, derives, attributes, capabilities and
/// whether a column is generated; awkward names become Rust names.
#[test]
fn options_shape_the_generated_entities() {
    let mut people = table(
        "People Records",
        vec![
            column("ID", "integer", ColumnType::Int),
            column("type", "text", ColumnType::Text),
            nullable("self", "text", ColumnType::Text),
            nullable(
                "CreatedAt",
                "timestamp without time zone",
                ColumnType::Timestamp,
            ),
            nullable("2fa", "boolean", ColumnType::Bool),
            nullable("HTTPStatus", "smallint", ColumnType::SmallInt),
            nullable("prefs", "jsonb", ColumnType::Json),
            DatabaseColumn::new("email", "citext", DatabaseColumnType::Unknown),
            supplied(
                column("status", "text", ColumnType::Text),
                Supplied::Default,
            ),
        ],
        &["ID"],
    );
    let counters = table(
        "counters",
        vec![
            identity(),
            supplied(
                column("hits", "bigint", ColumnType::BigInt),
                Supplied::Default,
            ),
        ],
        &["id"],
    );
    let mut sales = table(
        "orders",
        vec![column("id", "bigint", ColumnType::BigInt)],
        &["id"],
    );
    let options = SchemaOptions::new(Engine::Postgres)
        .capabilities(Capabilities::GET | Capabilities::UPDATE)
        .derive("serde::Serialize")
        .derive("Clone")
        .attribute("#[serde(rename_all = \"camelCase\")]")
        .database_type("CITEXT", "::std::string::String")
        .skip("skipped")
        .table(
            "crm.People Records",
            TableOptions::new()
                .name("Person")
                .capabilities(Capabilities::ALL)
                .derive("serde::Serialize")
                .derive("::std::cmp::PartialEq")
                .attribute("#[serde(rename = \"person\")] /* checked */ #[must_use]")
                .column(
                    "prefs",
                    ColumnOptions::new().ty("::std::collections::BTreeMap<String, String>"),
                )
                .column("status", ColumnOptions::new().generated(false))
                .column(
                    "self",
                    ColumnOptions::new()
                        .name("owner")
                        .attribute("#[serde(skip)]"),
                ),
        )
        .table("sales.orders", TableOptions::new().name("SalesOrder"));

    people.schema = Some("crm".to_owned());
    sales.schema = Some("sales".to_owned());

    crate::golden::check(
        "schema_options",
        &source(
            &postgres(vec![counters, people, sales, table("skipped", vec![], &[])]),
            &options,
        ),
    );
}
