//! How each dialect declares a column of a type of one's own.

use rupa_core::DialectId;
use rupa_core::custom::{CustomKind, CustomType};

use super::error::LabelRefusal;
use super::{SchemaError, literal};

/// The type of column `column`, which stores `ty`: the PostgreSQL type an enum
/// names, and text when it names none; MySQL's `ENUM(..)` with a binary
/// collation; on SQLite `VARCHAR(256)`, whose length SQLite does not check.
/// A composite is its PostgreSQL type, and refused elsewhere.
pub(super) fn type_name(
    column: &'static str,
    ty: &CustomType,
    dialect: DialectId,
) -> Result<String, SchemaError> {
    let labels = match ty.kind {
        CustomKind::Enum { labels } => labels,
        CustomKind::Composite { .. } => return composite(column, ty, dialect),
        _ => {
            return Err(SchemaError::UnsupportedType {
                column,
                kind: "custom",
                dialect,
                reason: "this version of rupa-sql does not know what the type stores",
            });
        }
    };

    match dialect {
        DialectId::Postgres => Ok(ty.name.map_or("TEXT", |name| name.quoted()).to_owned()),
        DialectId::MySql => mysql_enum(column, labels),
        _ => Ok("VARCHAR(256)".to_owned()),
    }
}

/// The PostgreSQL type of a composite column; the other engines have no
/// composite types.
fn composite(
    column: &'static str,
    ty: &CustomType,
    dialect: DialectId,
) -> Result<String, SchemaError> {
    match (dialect, ty.name) {
        (DialectId::Postgres, Some(name)) => Ok(name.quoted().to_owned()),
        _ => Err(SchemaError::UnsupportedType {
            column,
            kind: "composite",
            dialect,
            reason: "only PostgreSQL has composite types",
        }),
    }
}

/// `ENUM('a', 'b') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin`, unless MySQL
/// would store one of `labels` as another text. The table's collation is
/// usually case- and accent-insensitive, which would read `'a'` as the label
/// `'A'`; the binary one tells every label apart, as the other engines do.
fn mysql_enum(column: &'static str, labels: &[&'static str]) -> Result<String, SchemaError> {
    let mut out = String::from("ENUM(");

    for (i, &label) in labels.iter().enumerate() {
        let refuse = |reason| SchemaError::EnumLabel {
            column,
            label,
            dialect: DialectId::MySql,
            reason,
        };

        if label.ends_with(' ') {
            return Err(refuse(LabelRefusal::TrailingSpace));
        }

        if i > 0 {
            out.push_str(", ");
        }

        literal::quoted(label, DialectId::MySql, &mut out)
            .ok_or_else(|| refuse(LabelRefusal::Literal))?;
    }

    out.push_str(") CHARACTER SET utf8mb4 COLLATE utf8mb4_bin");

    Ok(out)
}
