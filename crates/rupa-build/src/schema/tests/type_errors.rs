//! Enums, composites and skipped columns that can't be generated as the
//! options say.

use super::types::{mysql_types, postgres_options, postgres_types};
use super::*;
use crate::schema::{CompositeOptions, EnumOptions};

/// [`postgres_types`] with `options` added to its own.
fn postgres_failure(options: impl FnOnce(SchemaOptions) -> SchemaOptions) -> SchemaError {
    failure(&postgres_types(), &options(postgres_options()))
}

/// [`mysql_types`] with `options`.
fn mysql_failure(options: SchemaOptions) -> SchemaError {
    failure(&mysql_types(), &options)
}

/// [`mysql_types`] with `invoices.kind` of `labels`.
fn kinds(labels: &[&str]) -> DatabaseSchema {
    let mut schema = mysql_types();

    schema.tables[0].columns[3] = labelled("kind", "enum", labels);

    schema
}

/// A PostgreSQL schema of `types` and no tables.
fn of_types(types: Vec<DatabaseType>) -> DatabaseSchema {
    let mut schema = postgres(Vec::new());

    schema.types = types;

    schema
}

/// MySQL options that share an enum between `columns`.
fn shared(columns: &[&str]) -> SchemaOptions {
    let options = columns
        .iter()
        .fold(EnumOptions::new(), |options, column| options.of(*column));

    SchemaOptions::new(Engine::MySql).enumeration("Shared", options)
}

#[test]
fn shared_columns_need_the_same_labels_and_a_set_their_order() {
    let different = mysql_failure(shared(&["orders.status", "invoices.kind"]));

    assert!(
        matches!(
            &different,
            SchemaError::LabelsDiffer { first_only, second_only, .. }
                if **first_only == ["new", "in progress", "done"] && **second_only == ["a", "b"]
        ),
        "{different}"
    );
    assert!(
        generate(
            &mysql_types(),
            &shared(&["orders.status", "invoices.status"])
        )
        .is_ok()
    );
}

#[test]
fn a_set_shares_an_enum_only_with_labels_in_its_order() {
    let mut schema = mysql_types();

    schema.tables[1].columns[2] = labelled("flags", "set", &["new", "in progress", "done"]);

    assert!(generate(&schema, &shared(&["orders.status", "orders.flags"])).is_ok());
    assert!(matches!(
        failure(&schema, &shared(&["invoices.status", "orders.flags"])),
        SchemaError::LabelOrder { first, second, .. }
            if first == "invoices.status" && second == "orders.flags"
    ));
}

#[test]
fn labels_without_a_variant_name_ask_for_one() {
    let cases: [(&[&str], &str); 4] = [
        (&["ok", ""], "Kind: \"\""),
        (&["ok", "1"], "Kind: \"1\""),
        (&["ok", "self"], "Kind: \"self\""),
        (&["ok", "--"], "Kind: \"--\""),
    ];

    for (labels, expected) in cases {
        let schema = kinds(labels);
        let options = SchemaOptions::new(Engine::MySql)
            .enumeration("Kind", EnumOptions::new().of("invoices.kind"));
        let error = failure(&schema, &options);

        assert!(
            matches!(
                &error,
                SchemaError::NoName { what: Named::Label, name, option: "EnumOptions::variant" }
                    if name == expected
            ),
            "{labels:?}: {error}"
        );
        assert!(
            generate(
                &schema,
                &SchemaOptions::new(Engine::MySql).enumeration(
                    "Kind",
                    EnumOptions::new()
                        .of("invoices.kind")
                        .variant(labels[1], "Other")
                )
            )
            .is_ok(),
            "{labels:?}"
        );
    }
}

#[test]
fn labels_that_give_one_variant_name_are_refused() {
    let error = failure(
        &kinds(&["in progress", "in_progress"]),
        &SchemaOptions::new(Engine::MySql),
    );

    assert!(
        matches!(
            &error,
            SchemaError::Collision { what: Named::Label, rust, first, second, option: "EnumOptions::variant" }
                if rust == "InProgress" && first == "in progress" && second == "in_progress"
        ),
        "{error}"
    );
}

#[test]
fn enum_options_that_name_nothing_are_refused() {
    let unknown_type = postgres_failure(|o| o.enumeration("X", EnumOptions::new().of("nope")));
    let composite = postgres_failure(|o| o.enumeration("X", EnumOptions::new().of("address")));
    let two_types =
        postgres_failure(|o| o.enumeration("X", EnumOptions::new().of("mood").of("grade")));
    let twice = postgres_failure(|o| o.enumeration("X", EnumOptions::new().of("sales.status")));
    let no_columns = postgres_failure(|o| o.enumeration("X", EnumOptions::new()));
    let unknown_label = postgres_failure(|o| {
        o.enumeration("X", EnumOptions::new().of("mood").variant("angry", "Angry"))
    });
    let existing = postgres_failure(|o| {
        o.enumeration(
            "crate::Priority",
            EnumOptions::new()
                .existing()
                .of("sales.priority")
                .derive("Hash"),
        )
    });

    assert!(matches!(unknown_type, SchemaError::UnknownType(ty) if ty == "nope"));
    assert!(matches!(composite, SchemaError::NotAnEnum { of, .. } if of == "address"));
    assert!(matches!(two_types, SchemaError::SeveralTypes { .. }));
    assert!(matches!(
        twice,
        SchemaError::SharedTwice { of, first, second }
            if of == "sales.status" && first == "Status" && second == "X"
    ));
    assert!(matches!(no_columns, SchemaError::NoColumns(name) if name == "X"));
    assert!(matches!(unknown_label, SchemaError::UnknownLabel { label, .. } if label == "angry"));
    assert!(matches!(existing, SchemaError::Existing(name) if name == "crate::Priority"));
}

#[test]
fn mysql_enum_options_that_name_no_enum_column_are_refused() {
    let skipped = SchemaOptions::new(Engine::MySql)
        .table(
            "orders",
            TableOptions::new().column("previous", ColumnOptions::new().skip()),
        )
        .enumeration("X", EnumOptions::new().of("orders.previous"));

    assert!(matches!(
        mysql_failure(shared(&["carts.status"])),
        SchemaError::UnknownTable(table) if table == "carts"
    ));
    assert!(matches!(
        mysql_failure(shared(&["orders.state"])),
        SchemaError::UnknownColumn { column, .. } if column == "state"
    ));
    assert!(matches!(
        mysql_failure(shared(&["orders.id"])),
        SchemaError::NotAnEnum { of, .. } if of == "orders.id"
    ));
    assert!(matches!(
        mysql_failure(shared(&["orders"])),
        SchemaError::UnknownTable(table) if table == "orders"
    ));
    assert!(matches!(
        mysql_failure(shared(&["orders.status"]).skip("orders")),
        SchemaError::SkippedTable(table) if table == "orders"
    ));
    assert!(matches!(
        mysql_failure(skipped),
        SchemaError::SkippedColumn { column, .. } if column == "previous"
    ));
}

#[test]
fn composite_options_that_name_nothing_are_refused() {
    let unknown = postgres_failure(|o| o.composite("nope", CompositeOptions::new()));
    let not_composite = postgres_failure(|o| o.composite("mood", CompositeOptions::new()));
    let attribute =
        postgres_failure(|o| o.composite("address", CompositeOptions::new().field("zip", "zip")));
    let collision = postgres_failure(|o| {
        o.composite(
            "address",
            CompositeOptions::new().field("zip code", "street"),
        )
    });

    assert!(matches!(unknown, SchemaError::UnknownType(ty) if ty == "nope"));
    assert!(matches!(not_composite, SchemaError::NotAComposite(ty) if ty == "mood"));
    assert!(matches!(
        attribute,
        SchemaError::UnknownAttribute { ty, attribute } if ty == "address" && attribute == "zip"
    ));
    assert!(matches!(
        collision,
        SchemaError::Collision {
            what: Named::Attribute,
            option: "CompositeOptions::field",
            ..
        }
    ));
}

#[test]
fn an_attribute_without_a_rust_type_fails_with_its_type() {
    let mut schema = postgres_types();
    let DatabaseTypeKind::Composite(attributes) = &mut schema.types[0].kind else {
        panic!("the first type is `address`");
    };

    attributes.push(DatabaseColumn::new(
        "area",
        "box",
        DatabaseColumnType::Unknown,
    ));

    assert!(matches!(
        failure(&schema, &postgres_options()),
        SchemaError::UnmappedAttribute { ty, attribute, declared }
            if ty == "address" && attribute == "area" && declared == "box"
    ));
    assert!(generate(&schema, &postgres_options().database_type("box", "String")).is_ok());
}

#[test]
fn a_column_without_a_rust_type_fails_unless_skipped() {
    let error = failure(&postgres_types(), &SchemaOptions::new(Engine::Postgres));

    assert!(
        matches!(
            &error,
            SchemaError::UnmappedType { column, declared, .. }
                if column == "search" && declared == "tsvector"
        ),
        "{error}"
    );
}

#[test]
fn a_skipped_column_takes_no_other_option_and_no_key_is_skipped() {
    let key = postgres_failure(|o| {
        o.table(
            "people",
            TableOptions::new().column("id", ColumnOptions::new().skip()),
        )
    });
    let typed = postgres_failure(|o| {
        o.table(
            "people",
            TableOptions::new()
                .column("legacy", ColumnOptions::new().skip())
                .column("search", ColumnOptions::new().skip().ty("String")),
        )
    });

    assert!(matches!(key, SchemaError::SkippedId { column, .. } if column == "id"));
    assert!(matches!(typed, SchemaError::SkippedColumn { column, .. } if column == "search"));
}

#[test]
fn a_type_named_like_a_table_is_refused() {
    let error = postgres_failure(|o| o.enumeration("People", EnumOptions::new().of("grade")));

    assert!(
        matches!(
            &error,
            SchemaError::Collision { what: Named::Type, rust, first, second, option: "SchemaOptions::enumeration" }
                if rust == "People" && first == "people" && second == "grade"
        ),
        "{error}"
    );
}

/// A MySQL column whose type the options set gets no enum, so labels
/// without a variant name don't matter; an enum can't be given it.
#[test]
fn a_mysql_column_of_a_type_the_options_set_gets_no_enum() {
    let schema = kinds(&["1", "2", "3"]);
    let given = SchemaOptions::new(Engine::MySql).table(
        "invoices",
        TableOptions::new().column("kind", ColumnOptions::new().ty("crate::Level")),
    );
    let replaced =
        SchemaOptions::new(Engine::MySql).database_type("enum('1','2','3')", "crate::Level");
    let shared = SchemaOptions::new(Engine::MySql)
        .database_type("enum('1','2','3')", "crate::Level")
        .enumeration("Level", EnumOptions::new().of("invoices.kind"));

    for options in [given, replaced] {
        let source = source(&schema, &options);

        assert!(!source.contains("InvoicesKind"), "{source}");
        assert!(
            source.contains("pub kind: ::std::option::Option<crate::Level>,"),
            "{source}"
        );
    }

    assert!(matches!(
        failure(&schema, &shared),
        SchemaError::OverriddenColumn { enumeration, of }
            if enumeration == "Level" && of == "invoices.kind"
    ));
}

#[test]
fn an_enum_type_without_labels_is_refused() {
    let schema = of_types(vec![enum_type("nothing", &[])]);
    let error = failure(&schema, &SchemaOptions::new(Engine::Postgres));

    assert!(
        matches!(&error, SchemaError::EmptyEnum(ty) if ty == "nothing"),
        "{error}"
    );
}
