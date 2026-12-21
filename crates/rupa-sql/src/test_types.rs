//! Custom types the unit tests of several modules share.

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::ColumnType;

/// A composite type whose name needs quoting.
pub(crate) static POINT: CustomType = CustomType::composite(
    TypeName::new(Some("Geo Types"), "point", r#""Geo Types"."point""#),
    &[
        CompositeField::new("x", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
        CompositeField::new("y", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
    ],
);
