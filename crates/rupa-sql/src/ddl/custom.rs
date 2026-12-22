//! How each dialect declares a column of a type of one's own.

use std::borrow::Cow;

use rupa_core::DialectId;
use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::schema::{ColumnDef, ColumnType, TypeRef};

use super::error::LabelRefusal;
use super::{SchemaError, literal, types};

/// The labels an enum has once the steps before the one being written ran,
/// if those steps created it. Not public API.
#[doc(hidden)]
pub type CurrentLabels<'a> = &'a dyn Fn(TypeRef) -> Option<Vec<&'a str>>;

/// Which kind of MySQL column holds labels: one of them, or a set of them.
#[derive(Debug, Clone, Copy)]
enum Labels {
    /// `ENUM(..)`.
    Enum,
    /// `SET(..)`.
    Set,
}

/// The type of `column`, which stores `ty`: the PostgreSQL type an enum
/// names, and text when it names none; MySQL's `ENUM(..)` with a binary
/// collation; on SQLite `VARCHAR(256)`, whose length SQLite does not check.
/// A composite is its PostgreSQL type, and an array its element's type
/// followed by `[]`; the other engines refuse both. A set is PostgreSQL's
/// `BIT(64)`, MySQL's `SET(..)` and SQLite's `INTEGER`. MySQL's lists the
/// labels `current` has for the enum, or else the declared ones.
pub(super) fn type_name(
    column: &ColumnDef,
    ty: &CustomType,
    dialect: DialectId,
    current: CurrentLabels<'_>,
) -> Result<String, SchemaError> {
    match ty.kind {
        CustomKind::Enum { .. } => {}
        CustomKind::Composite { .. } => return composite(column.name, ty, dialect),
        CustomKind::Array {
            column: element, ..
        } => return array(column, element, dialect, current),
        CustomKind::Set { of } => return set(column.name, of, dialect, current),
        _ => {
            return Err(SchemaError::UnsupportedType {
                column: column.name,
                kind: "custom",
                dialect,
                reason: "this version of rupa-sql does not know what the type stores",
            });
        }
    }

    match dialect {
        DialectId::Postgres => Ok(ty.name.map_or("TEXT", |name| name.quoted()).to_owned()),
        DialectId::MySql => mysql_labels(column.name, &labels(ty, current), Labels::Enum),
        _ => Ok("VARCHAR(256)".to_owned()),
    }
}

/// The labels `current` has for the enum `ty`, or else its own.
fn labels<'a>(ty: &CustomType, current: CurrentLabels<'a>) -> Cow<'a, [&'a str]> {
    ty.name
        .and_then(|name| current(name.into()))
        .map_or(Cow::Borrowed(ty.labels()), Cow::Owned)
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

/// The PostgreSQL type of an array column: its element's type and `[]`.
/// The element's length or precision is part of it, though PostgreSQL
/// checks neither in an array, and no `CHECK` bounds an element's bytes.
fn array(
    column: &ColumnDef,
    element: ColumnType,
    dialect: DialectId,
    current: CurrentLabels<'_>,
) -> Result<String, SchemaError> {
    let element = ColumnDef::new(column.name, element);

    match dialect {
        DialectId::Postgres => Ok(types::type_name(&element, dialect, current)? + "[]"),
        _ => Err(SchemaError::UnsupportedType {
            column: column.name,
            kind: "array",
            dialect,
            reason: "only PostgreSQL has array types; mark the field `#[column(json)]` to store it as JSON",
        }),
    }
}

/// The type of a set column of the enum `of`: 64 bits, so a label added
/// later never changes it, or MySQL's own `SET(..)` of its labels.
fn set(
    column: &'static str,
    of: &CustomType,
    dialect: DialectId,
    current: CurrentLabels<'_>,
) -> Result<String, SchemaError> {
    match dialect {
        DialectId::Postgres => Ok("BIT(64)".to_owned()),
        DialectId::MySql => mysql_labels(column, &labels(of, current), Labels::Set),
        _ => Ok("INTEGER".to_owned()),
    }
}

/// `ENUM('a', 'b') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin`, or `SET(..)`
/// of the same, unless MySQL would store one of `labels` as another text.
/// The table's collation is usually case- and accent-insensitive, which
/// would read `'a'` as the label `'A'`; the binary one tells every label
/// apart, as the other engines do. A set's labels can't hold a comma.
fn mysql_labels(
    column: &'static str,
    labels: &[&str],
    kind: Labels,
) -> Result<String, SchemaError> {
    let mut out = String::from(match kind {
        Labels::Enum => "ENUM(",
        Labels::Set => "SET(",
    });

    for (i, label) in labels.iter().enumerate() {
        let refuse = |reason| SchemaError::EnumLabel {
            column,
            label: (*label).to_owned(),
            dialect: DialectId::MySql,
            reason,
        };

        if label.ends_with(' ') {
            return Err(refuse(LabelRefusal::TrailingSpace));
        }

        if matches!(kind, Labels::Set) && label.contains(',') {
            return Err(refuse(LabelRefusal::Comma));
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
