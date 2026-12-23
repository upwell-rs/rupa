//! Which rows make a schema and which are refused.

use std::convert::Infallible;

use super::*;
use crate::database::read::rows::NamespaceRow;

fn table_row(name: &str) -> TableRow {
    TableRow {
        schema: None,
        name: name.to_owned(),
        comment: None,
    }
}

fn column_row(owner: &str, name: &str) -> ColumnRow {
    ColumnRow {
        of_type: 0,
        schema: None,
        owner: owner.to_owned(),
        name: name.to_owned(),
        declared: "integer".to_owned(),
        builtin: 1,
        type_schema: None,
        type_name: None,
        array: 0,
        nullable: 1,
        supplied: None,
        comment: None,
    }
}

fn unique_row(owner: &str, position: i64, column: &str) -> KeyRow {
    KeyRow {
        schema: None,
        owner: owner.to_owned(),
        kind: "unique".to_owned(),
        name: None,
        position,
        column: column.to_owned(),
        referenced_schema: None,
        referenced_table: None,
        referenced_column: None,
        on_update: None,
        on_delete: None,
    }
}

fn index_row(sql: &str) -> IndexRow {
    IndexRow {
        schema: None,
        owner: "notes".to_owned(),
        name: "notes_title".to_owned(),
        unique: 0,
        position: 1,
        column: None,
        prefix: None,
        expression: None,
        predicate: None,
        definition: Some(sql.to_owned()),
    }
}

/// Why `rows` make no schema on `engine`.
fn refused(engine: Engine, rows: Rows) -> ReadError<Infallible> {
    assemble(engine, rows).expect_err("the rows are refused")
}

#[test]
fn owners_are_found_in_any_order() {
    let schema = assemble::<Infallible>(
        Engine::Postgres,
        Rows {
            tables: vec![table_row("b"), table_row("a")],
            columns: vec![column_row("a", "x"), column_row("b", "y")],
            keys: vec![
                unique_row("b", 1, "y"),
                unique_row("b", 1, "x"),
                unique_row("b", 2, "y"),
            ],
            ..Rows::default()
        },
    )
    .expect("the rows agree");

    assert_eq!(schema.tables[0].name, "a");
    assert_eq!(schema.tables[0].columns[0].name, "x");
    assert_eq!(schema.tables[1].columns[0].name, "y");
    assert_eq!(
        schema.tables[1].uniques,
        [
            DatabaseUnique::new(vec!["y".to_owned()]),
            DatabaseUnique::new(vec!["x".to_owned(), "y".to_owned()]),
        ]
    );
}

#[test]
fn rows_of_a_missing_table_report_a_change() {
    let error = refused(
        Engine::Postgres,
        Rows {
            columns: vec![column_row("late", "id")],
            ..Rows::default()
        },
    );

    assert!(matches!(error, ReadError::Changed(name) if name == "late"));
}

#[test]
fn codes_rupa_does_not_know_are_refused() {
    let error = refused(
        Engine::Postgres,
        Rows {
            tables: vec![table_row("notes")],
            columns: vec![ColumnRow {
                supplied: Some("magic".to_owned()),
                ..column_row("notes", "id")
            }],
            ..Rows::default()
        },
    );

    assert!(matches!(
        error,
        ReadError::Unexpected { object, found } if object == "id" && found == "magic"
    ));
}

#[test]
fn a_foreign_key_needs_actions_rupa_knows() {
    let read = |on_delete: Option<&str>| {
        refused(
            Engine::Postgres,
            Rows {
                tables: vec![table_row("notes")],
                keys: vec![KeyRow {
                    kind: "foreign".to_owned(),
                    referenced_table: Some("notes".to_owned()),
                    referenced_column: Some("id".to_owned()),
                    on_update: Some("CASCADE".to_owned()),
                    on_delete: on_delete.map(str::to_owned),
                    ..unique_row("notes", 1, "parent")
                }],
                ..Rows::default()
            },
        )
    };

    assert!(matches!(read(None), ReadError::Changed(name) if name == "notes"));
    assert!(matches!(
        read(Some("EXPLODE")),
        ReadError::Unexpected { object, found } if object == "notes" && found == "EXPLODE"
    ));
}

#[test]
fn mysql_needs_a_selected_database() {
    let error = refused(
        Engine::MySql,
        Rows {
            namespace: vec![NamespaceRow { name: None }],
            ..Rows::default()
        },
    );

    assert!(matches!(error, ReadError::NoDatabase));
}

#[test]
fn unreadable_sqlite_definitions_are_refused() {
    let read = |sql| {
        refused(
            Engine::Sqlite,
            Rows {
                tables: vec![table_row("notes")],
                indexes: vec![index_row(sql)],
                ..Rows::default()
            },
        )
    };

    assert!(matches!(
        read("CREATE INDEX i ON notes ('a)"),
        ReadError::Definition { index, .. } if index == "notes_title"
    ));
    assert!(matches!(
        read("CREATE INDEX i ON notes (a, b)"),
        ReadError::Unexpected { object, .. } if object == "notes_title"
    ));
}

fn object_row(kind: &str, name: &str, id: i64, argument: Option<&str>) -> ObjectRow {
    ObjectRow {
        kind: kind.to_owned(),
        schema: None,
        name: name.to_owned(),
        id,
        argument: argument.map(str::to_owned),
        table: None,
    }
}

#[test]
fn a_routine_takes_the_arguments_of_all_its_rows() {
    let rows = Rows {
        objects: vec![
            object_row("view", "totals", 1, None),
            object_row("function", "sum", 3, Some("text")),
            object_row("function", "sum", 3, Some("text")),
            object_row("function", "sum", 2, None),
            object_row("function", "sum", 4, Some("integer")),
        ],
        ..Rows::default()
    };
    let schema = assemble::<Infallible>(Engine::Postgres, rows).expect("the rows assemble");
    let objects: Vec<_> = schema.objects.iter().map(ToString::to_string).collect();

    assert_eq!(
        objects,
        [
            "function `sum()`",
            "function `sum(integer)`",
            "function `sum(text, text)`",
            "view `totals`"
        ]
    );
}

#[test]
fn an_object_of_an_unknown_kind_is_refused() {
    let error = refused(
        Engine::Postgres,
        Rows {
            objects: vec![object_row("rule", "totals", 1, None)],
            ..Rows::default()
        },
    );

    assert!(
        matches!(&error, ReadError::Unexpected { object, found } if object == "totals" && found == "rule"),
        "{error:?}"
    );
}
