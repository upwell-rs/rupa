//! Schemas and options the generator refuses.

use super::*;

/// A schema with `notes (id, title, data)`.
fn notes() -> DatabaseSchema {
    postgres(vec![table(
        "notes",
        vec![
            identity(),
            column("title", "text", ColumnType::Text),
            DatabaseColumn::new("search", "tsvector", DatabaseColumnType::Unknown),
        ],
        &["id"],
    )])
}

/// `notes` with `search` given a type.
fn options() -> SchemaOptions {
    SchemaOptions::new(Engine::Postgres).table(
        "notes",
        TableOptions::new().column("search", ColumnOptions::new().ty("String")),
    )
}

#[test]
fn a_column_without_a_rust_type_fails_with_its_table_column_and_type() {
    let error = failure(&notes(), &SchemaOptions::new(Engine::Postgres));
    let mut array = notes();

    assert!(
        matches!(
            &error,
            SchemaError::UnmappedType { table, column, declared }
                if table == "notes" && column == "search" && declared == "tsvector"
        ),
        "{error}"
    );

    array.tables[0].columns[2].ty =
        DatabaseColumnType::Array(Box::new(DatabaseColumnType::Named {
            schema: None,
            name: "mood".to_owned(),
        }));

    assert!(matches!(
        failure(&array, &SchemaOptions::new(Engine::Postgres)),
        SchemaError::UnmappedType { .. }
    ));
    assert!(generate(&notes(), &options()).is_ok());
    assert!(
        generate(
            &notes(),
            &SchemaOptions::new(Engine::Postgres).database_type("TSVECTOR", "String")
        )
        .is_ok()
    );
}

#[test]
fn options_that_name_nothing_are_refused() {
    let unknown_table = options().table("tags", TableOptions::new());
    let unknown_column = options().table(
        "notes",
        TableOptions::new().column("body", ColumnOptions::new()),
    );
    let skipped = options().skip("tags");
    let skipped_with_options = options().skip("notes");

    assert!(matches!(
        failure(&notes(), &unknown_table),
        SchemaError::UnknownTable(table) if table == "tags"
    ));
    assert!(matches!(
        failure(&notes(), &unknown_column),
        SchemaError::UnknownColumn { table, column } if table == "notes" && column == "body"
    ));
    assert!(matches!(
        failure(&notes(), &skipped),
        SchemaError::UnknownTable(table) if table == "tags"
    ));
    assert!(matches!(
        failure(&notes(), &skipped_with_options),
        SchemaError::SkippedTable(table) if table == "notes"
    ));
}

#[test]
fn option_text_that_does_not_parse_is_refused() {
    let cases = [
        (options().derive("serde::Serialize<T>"), Expected::Derive),
        (options().derive("not a path"), Expected::Derive),
        (options().attribute("serde(skip)"), Expected::Attribute),
        (options().attribute(""), Expected::Attribute),
        (options().attribute("#![inner]"), Expected::Attribute),
        (options().database_type("citext", "String,"), Expected::Type),
        (
            options().table(
                "notes",
                TableOptions::new()
                    .name("Two Words")
                    .column("search", ColumnOptions::new().ty("String")),
            ),
            Expected::Identifier,
        ),
        (
            options().table(
                "notes",
                TableOptions::new().column("search", ColumnOptions::new().ty("} fn evil() {")),
            ),
            Expected::Type,
        ),
        (
            options().table(
                "notes",
                TableOptions::new()
                    .column("search", ColumnOptions::new().ty("String").name("type")),
            ),
            Expected::Identifier,
        ),
    ];

    for (options, expected) in cases {
        let error = failure(&notes(), &options);

        assert!(
            matches!(&error, SchemaError::Option { expected: found, .. } if *found == expected),
            "{error}"
        );
    }

    assert!(matches!(
        failure(&notes(), &options().attribute("#[entity(get)]")),
        SchemaError::ReservedAttribute(name) if name == "entity"
    ));
}

#[test]
fn an_option_error_names_the_option_and_what_it_is_set_for() {
    let cases = [
        (
            options().derive("not a path"),
            "SchemaOptions::derive",
            OptionScope::Schema,
        ),
        (
            options().database_type("CITEXT", "String,"),
            "SchemaOptions::database_type",
            OptionScope::DatabaseType("CITEXT".to_owned()),
        ),
        (
            options().table(
                "notes",
                TableOptions::new()
                    .name("Two Words")
                    .column("search", ColumnOptions::new().ty("String")),
            ),
            "TableOptions::name",
            OptionScope::Table("notes".to_owned()),
        ),
        (
            options().table(
                "notes",
                TableOptions::new().column("search", ColumnOptions::new().ty("} fn evil() {")),
            ),
            "ColumnOptions::ty",
            OptionScope::Column {
                table: "notes".to_owned(),
                column: "search".to_owned(),
            },
        ),
    ];

    for (options, option, scope) in cases {
        let error = failure(&notes(), &options);

        assert!(
            matches!(
                &error,
                SchemaError::Option { option: found, scope: at, .. }
                    if *found == option && *at == scope
            ),
            "{error}"
        );
    }

    assert!(
        failure(&notes(), &options().database_type("CITEXT", "String,"))
            .to_string()
            .starts_with(
                "the option `SchemaOptions::database_type` for `CITEXT` is `String,`, which \
                 isn't a Rust type: "
            )
    );
}

#[test]
fn derives_of_one_name_but_different_paths_are_refused() {
    let clashes = [
        (
            options()
                .derive("serde::Serialize")
                .derive("other::Serialize"),
            "serde::Serialize",
            "other::Serialize",
        ),
        (
            options().table(
                "notes",
                TableOptions::new()
                    .derive("derivative::Debug")
                    .column("search", ColumnOptions::new().ty("String")),
            ),
            "::std::fmt::Debug",
            "derivative::Debug",
        ),
        (
            options().derive("my::Entity"),
            "__rupa::Entity",
            "my::Entity",
        ),
    ];
    let repeats = options()
        .derive("serde::Serialize")
        .derive("::serde::Serialize")
        .derive("Clone")
        .derive("std::fmt::Debug")
        .derive("rupa::Entity");

    for (options, expected_first, expected_second) in clashes {
        let error = failure(&notes(), &options);

        assert!(
            matches!(
                &error,
                SchemaError::DeriveClash { first, second }
                    if first == expected_first && second == expected_second
            ),
            "{error}"
        );
    }

    assert!(source(&notes(), &repeats).contains(
        "#[derive(::std::fmt::Debug, ::std::clone::Clone, __rupa::Entity, serde::Serialize)]"
    ));
}

#[test]
fn a_database_type_given_again_replaces_the_earlier_one() {
    let options = SchemaOptions::new(Engine::Postgres)
        .database_type("tsvector", "String")
        .database_type("TSVECTOR", "crate::Search");

    assert!(
        source(&notes(), &options).contains("pub search: ::std::option::Option<crate::Search>,")
    );
}

#[test]
fn names_that_collide_or_give_nothing_are_refused() {
    let tables = postgres(vec![
        table("order_lines", vec![identity()], &["id"]),
        table("OrderLines", vec![identity()], &["id"]),
    ]);
    let columns = postgres(vec![table(
        "notes",
        vec![
            identity(),
            column("Title", "text", ColumnType::Text),
            column("title", "text", ColumnType::Text),
        ],
        &["id"],
    )]);
    let nameless = postgres(vec![table("2fa", vec![identity()], &["id"])]);
    let options = SchemaOptions::new(Engine::Postgres);
    let renamed =
        SchemaOptions::new(Engine::Postgres).table("2fa", TableOptions::new().name("TwoFactor"));

    assert!(matches!(
        failure(&tables, &options),
        SchemaError::Collision { what: Named::Table, rust, first, second, .. }
            if rust == "OrderLines" && first == "order_lines" && second == "OrderLines"
    ));
    assert!(matches!(
        failure(&columns, &options),
        SchemaError::Collision { what: Named::Column, rust, .. } if rust == "title"
    ));
    assert!(matches!(
        failure(&nameless, &options),
        SchemaError::NoName { what: Named::Table, name, .. } if name == "2fa"
    ));
    assert!(source(&nameless, &renamed).contains("pub struct TwoFactor {"));
}

#[test]
fn a_marker_takes_no_entity_options() {
    let schema = postgres(vec![table(
        "log",
        vec![column("entry", "text", ColumnType::Text)],
        &[],
    )]);
    let cases = [
        TableOptions::new().derive("serde::Serialize"),
        TableOptions::new().attribute("#[must_use]"),
        TableOptions::new().capabilities(Capabilities::GET),
        TableOptions::new().column("entry", ColumnOptions::new().attribute("#[allow(unused)]")),
    ];
    let named = SchemaOptions::new(Engine::Postgres).table("log", TableOptions::new().name("Log"));

    for table_options in cases {
        let options = SchemaOptions::new(Engine::Postgres).table("log", table_options);

        assert!(matches!(
            failure(&schema, &options),
            SchemaError::Marker(table) if table == "log"
        ));
    }

    assert!(generate(&schema, &named).is_ok());
}

#[test]
fn options_for_another_engine_are_refused() {
    assert!(matches!(
        failure(&notes(), &SchemaOptions::new(Engine::MySql)),
        SchemaError::Engine {
            options: Engine::MySql,
            schema: Engine::Postgres
        }
    ));
}

#[test]
fn generating_from_a_database_checks_the_stream_and_defaults_to_its_engine() {
    let bad = crate::Migrations::from_database("a/b", notes()).schema(options());
    let mysql = crate::Migrations::from_database("primary", notes())
        .schema(SchemaOptions::new(Engine::MySql));
    let mut plain = notes();

    plain.tables[0].columns.pop();

    assert!(
        matches!(bad.generate(&mut Vec::new()), Err(crate::Error::Stream(stream)) if stream == "a/b")
    );
    assert!(matches!(
        mysql.generate(&mut Vec::new()),
        Err(crate::Error::Schema(SchemaError::Engine { .. }))
    ));
    assert_eq!(
        crate::Migrations::from_database("primary", plain.clone())
            .generate(&mut Vec::new())
            .expect("the schema generates"),
        source(&plain, &SchemaOptions::new(Engine::Postgres))
    );
}

/// The types are generated before `OUT_DIR` is read, so a build script
/// outside Cargo, as this test runs, hears of a schema error first.
#[test]
fn a_missing_out_dir_is_reported_once_the_types_generate() {
    assert!(
        std::env::var_os("OUT_DIR").is_none(),
        "tests run without OUT_DIR"
    );
    assert!(matches!(
        crate::Migrations::from_database("a/b", notes()).compile(),
        Err(crate::Error::Stream(_))
    ));
    assert!(matches!(
        crate::Migrations::from_database("primary", notes()).compile(),
        Err(crate::Error::Schema(SchemaError::UnmappedType { .. }))
    ));
    assert!(matches!(
        crate::Migrations::from_database("primary", notes())
            .schema(options())
            .compile(),
        Err(crate::Error::Env("OUT_DIR"))
    ));
}
