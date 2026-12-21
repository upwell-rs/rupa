//! Composite columns: their PostgreSQL type, refused on the other dialects.

use super::*;
use crate::test_types::POINT;

/// A table with the one column `at` of [`POINT`].
fn places() -> Table {
    Table::named("places").column(ColumnDef::new("at", ColumnType::Custom(&POINT)))
}

#[test]
fn a_composite_is_its_postgresql_type() {
    let [postgres, ..] = all(&SchemaOp::CreateTable(places()));

    assert_eq!(
        postgres.expect("renders on PostgreSQL"),
        r#"CREATE TABLE "places" ("at" "Geo Types"."point" NOT NULL)"#
    );
}

#[test]
fn the_other_dialects_refuse_a_composite_column() {
    let [_, mysql, sqlite] = all(&SchemaOp::CreateTable(places()));

    for (refused, dialect) in [(mysql, DialectId::MySql), (sqlite, DialectId::Sqlite)] {
        assert_eq!(
            schema_error(refused),
            SchemaError::UnsupportedType {
                column: "at",
                kind: "composite",
                dialect,
                reason: "only PostgreSQL has composite types",
            }
        );
    }
}
