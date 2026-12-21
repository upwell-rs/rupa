//! Enum columns, and the labels a dialect cannot keep.

use rupa_core::SqlType;
use rupa_core::custom::{CustomType, EnumLabel, TypeName};

use rupa_core::ir::BinOp;
use rupa_core::schema::{Check, DdlExpr};

use super::expressions::{binary, column, param};
use super::*;

/// An enum whose name and labels need quoting.
static STATUS: CustomType =
    CustomType::enumeration(&["new", "On Hold", "it's \"done\""]).named(TypeName::new(
        Some("Order Types"),
        "order \"status\"",
        "\"Order Types\".\"order \"\"status\"\"\"",
    ));

/// An enum without a PostgreSQL type.
static SIZE: CustomType = CustomType::enumeration(&["small", "large"]);

/// A table with the one column `state` of the type `ty`.
fn orders(ty: &'static CustomType) -> Table {
    Table::named("orders").column(ColumnDef::new("state", ColumnType::Custom(ty)))
}

/// Why `labels` are refused as a column's type, per dialect.
fn refusal(labels: &'static CustomType) -> [Option<SchemaError>; 3] {
    all(&SchemaOp::CreateTable(orders(labels))).map(|sql| match sql {
        Ok(_) => None,
        refused => Some(schema_error(refused)),
    })
}

#[test]
fn a_named_enum_is_its_type_a_list_of_labels_and_text() {
    let [postgres, mysql, sqlite] = ok(&SchemaOp::CreateTable(orders(&STATUS)));

    assert_eq!(
        postgres,
        r#"CREATE TABLE "orders" ("state" "Order Types"."order ""status""" NOT NULL)"#
    );
    assert_eq!(
        mysql,
        r#"CREATE TABLE `orders` (`state` ENUM('new', 'On Hold', 'it''s "done"') NOT NULL)"#
    );
    assert_eq!(
        sqlite,
        r#"CREATE TABLE "orders" ("state" VARCHAR(256) NOT NULL)"#
    );
}

#[test]
fn an_unnamed_enum_is_text_on_postgres() {
    let [postgres, mysql, sqlite] = ok(&SchemaOp::CreateTable(orders(&SIZE)));

    assert_eq!(postgres, r#"CREATE TABLE "orders" ("state" TEXT NOT NULL)"#);
    assert!(mysql.contains("ENUM('small', 'large')"), "{mysql}");
    assert!(sqlite.contains("VARCHAR(256)"), "{sqlite}");
}

/// A label's length is bounded everywhere, so MySQL can key the column.
#[test]
fn an_enum_is_a_key_on_every_dialect() {
    for sql in ok(&SchemaOp::CreateTable(
        orders(&STATUS).primary_key(["state"]),
    )) {
        assert!(sql.contains("PRIMARY KEY"), "{sql}");
    }
}

#[test]
fn a_default_is_the_labels_text() {
    let done = Value::Enum(EnumLabel::new(&STATUS, 2));
    let column =
        ColumnDef::new("state", ColumnType::Custom(&STATUS)).default(ColumnDefault::Value(done));

    for sql in ok(&SchemaOp::CreateTable(
        Table::named("orders").column(column),
    )) {
        assert!(sql.contains(r#"DEFAULT 'it''s "done"'"#), "{sql}");
    }
}

#[test]
fn a_cast_names_the_type_or_what_stores_its_labels() {
    let named = SqlType::Custom(&STATUS);
    let unnamed = SqlType::Custom(&SIZE);
    let cases: [(&dyn Syntax, &str, &str); 3] = [
        (
            &crate::postgres::Postgres,
            r#"CAST(x AS "Order Types"."order ""status""")"#,
            "CAST(x AS text)",
        ),
        (&crate::mysql::MySql, "CAST(x AS CHAR)", "CAST(x AS CHAR)"),
        (&crate::sqlite::Sqlite, "CAST(x AS TEXT)", "CAST(x AS TEXT)"),
    ];

    for (syntax, of_named, of_unnamed) in cases {
        assert_eq!(syntax.cast("x", named).expect("a cast"), of_named);
        assert_eq!(syntax.cast("x", unnamed).expect("a cast"), of_unnamed);
    }
}

/// MySQL drops the spaces a label ends with, and reads a backslash as its
/// SQL mode says; the others store labels as text or name a type.
#[test]
fn mysql_refuses_labels_it_would_change() {
    static SPACED: CustomType = CustomType::enumeration(&["new", "old "]);
    static ESCAPED: CustomType = CustomType::enumeration(&["a\\b"]);
    static NUL: CustomType = CustomType::enumeration(&["a\0b"]);

    let cases = [
        (&SPACED, "old ", LabelRefusal::TrailingSpace),
        (&ESCAPED, "a\\b", LabelRefusal::Literal),
        (&NUL, "a\0b", LabelRefusal::Literal),
    ];

    for (labels, label, reason) in cases {
        assert_eq!(
            refusal(labels),
            [
                None,
                Some(SchemaError::EnumLabel {
                    column: "state",
                    label,
                    dialect: DialectId::MySql,
                    reason,
                }),
                None,
            ]
        );
    }
}

/// Whether two labels that differ only in case are one depends on the
/// column's collation, which the server knows.
#[test]
fn labels_that_differ_in_case_are_left_to_the_server() {
    static CASED: CustomType = CustomType::enumeration(&["a", "A"]);

    assert_eq!(refusal(&CASED), [None, None, None]);
}

/// A label in a check is a quoted literal on every dialect.
#[test]
fn a_check_compares_with_a_quoted_label() {
    let done = Value::Enum(EnumLabel::new(&STATUS, 2));
    let check = Check::new(
        "orders_open",
        DdlExpr::new(binary(BinOp::Ne, column("state"), param(done))),
    );

    for sql in ok(&SchemaOp::CreateTable(orders(&STATUS).check(check))) {
        assert!(sql.contains(r#"<> 'it''s "done"')"#), "{sql}");
    }
}
