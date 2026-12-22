//! Array and set columns: an array is PostgreSQL's alone, a set is a column
//! on every engine.

use rupa_core::SqlType;
use rupa_core::custom::{CustomType, LabelBits, LabelSet, SetBits, TypeName};

use super::*;
use crate::ddl::LabelRefusal;
use crate::test_types::POINT;

/// An enum of a type in another schema.
static STATUS: CustomType = CustomType::enumeration(&["new", "On Hold"]).named(TypeName::new(
    Some("Order Types"),
    "status",
    "\"Order Types\".\"status\"",
));

/// An enum of a label MySQL can't keep in a set.
static COMMA: CustomType = CustomType::enumeration(&["a", "b,c"]);

static COUNTS: CustomType = CustomType::array(SqlType::I32, ColumnType::Int);
static CODES: CustomType = CustomType::array(SqlType::Text, ColumnType::VarChar(8));
static BLOBS: CustomType = CustomType::array(SqlType::Bytes, ColumnType::Bytes);
static POINTS: CustomType = CustomType::array(SqlType::Custom(&POINT), ColumnType::Custom(&POINT));
static STATUSES: CustomType =
    CustomType::array(SqlType::Custom(&STATUS), ColumnType::Custom(&STATUS));
static STATUS_SET: CustomType = CustomType::set(&STATUS);
static COMMA_SET: CustomType = CustomType::set(&COMMA);

/// A table with the one column `value` of `ty`.
fn things(ty: &'static CustomType) -> Table {
    Table::named("things").column(ColumnDef::new("value", ColumnType::Custom(ty)))
}

#[test]
fn an_array_is_its_elements_type_on_postgres() {
    let cases: [(&'static CustomType, &str); 5] = [
        (&COUNTS, "INTEGER[]"),
        (&CODES, "VARCHAR(8)[]"),
        (&BLOBS, "BYTEA[]"),
        (&POINTS, r#""Geo Types"."point"[]"#),
        (&STATUSES, r#""Order Types"."status"[]"#),
    ];

    for (ty, expected) in cases {
        let [postgres, ..] = all(&SchemaOp::CreateTable(things(ty)));

        assert_eq!(
            postgres.expect("renders on PostgreSQL"),
            format!(r#"CREATE TABLE "things" ("value" {expected} NOT NULL)"#)
        );
    }
}

#[test]
fn the_other_dialects_refuse_an_array_column_with_the_json_hint() {
    let [_, mysql, sqlite] = all(&SchemaOp::CreateTable(things(&COUNTS)));

    for (refused, dialect) in [(mysql, DialectId::MySql), (sqlite, DialectId::Sqlite)] {
        let SchemaError::UnsupportedType {
            column,
            kind,
            dialect: refused_on,
            reason,
        } = schema_error(refused)
        else {
            panic!("expected an unsupported type");
        };

        assert_eq!((column, kind, refused_on), ("value", "array", dialect));
        assert!(reason.contains("#[column(json)]"), "{reason}");
    }
}

#[test]
fn a_set_is_64_bits_a_mysql_set_and_an_integer() {
    let [postgres, mysql, sqlite] = ok(&SchemaOp::CreateTable(things(&STATUS_SET)));

    assert_eq!(
        postgres,
        r#"CREATE TABLE "things" ("value" BIT(64) NOT NULL)"#
    );
    assert_eq!(
        mysql,
        "CREATE TABLE `things` (`value` SET('new', 'On Hold') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL)"
    );
    assert_eq!(
        sqlite,
        r#"CREATE TABLE "things" ("value" INTEGER NOT NULL)"#
    );
}

#[test]
fn mysql_refuses_a_set_label_with_a_comma() {
    let [postgres, mysql, sqlite] = all(&SchemaOp::CreateTable(things(&COMMA_SET)));

    assert!(postgres.is_ok() && sqlite.is_ok());
    assert_eq!(
        schema_error(mysql),
        SchemaError::EnumLabel {
            column: "value",
            label: "b,c".to_owned(),
            dialect: DialectId::MySql,
            reason: LabelRefusal::Comma,
        }
    );
}

#[test]
fn an_array_or_a_set_has_no_default_literal() {
    for ty in [&COUNTS, &STATUS_SET] {
        let empty = match ty.is_set() {
            true => Value::Set(LabelSet::new(ty, SetBits(0), LabelBits(0))),
            false => Value::Array(rupa_core::custom::ArrayValue::new(ty, Vec::new())),
        };
        let table = Table::named("things").column(
            ColumnDef::new("value", ColumnType::Custom(ty)).default(ColumnDefault::Value(empty)),
        );

        for rendered in all(&SchemaOp::CreateTable(table)) {
            assert!(rendered.is_err(), "{rendered:?}");
        }
    }
}

#[test]
fn a_cast_to_an_array_names_its_element_and_a_set_its_bits() {
    let cases = [
        (SqlType::Custom(&COUNTS), "CAST(x AS integer[])"),
        (SqlType::Custom(&CODES), "CAST(x AS text[])"),
        (
            SqlType::Custom(&POINTS),
            r#"CAST(x AS "Geo Types"."point"[])"#,
        ),
        (SqlType::Custom(&STATUS_SET), "CAST(x AS bit(64))"),
    ];

    for (ty, expected) in cases {
        assert_eq!(
            crate::postgres::Postgres.cast("x", ty).expect("castable"),
            expected
        );
    }

    assert!(
        crate::mysql::MySql
            .cast("x", SqlType::Custom(&COUNTS))
            .is_err()
    );
    assert!(
        crate::sqlite::Sqlite
            .cast("x", SqlType::Custom(&COUNTS))
            .is_err()
    );
    assert_eq!(
        crate::sqlite::Sqlite
            .cast("x", SqlType::Custom(&STATUS_SET))
            .expect("a set's bits"),
        "CAST(x AS INTEGER)"
    );
}
