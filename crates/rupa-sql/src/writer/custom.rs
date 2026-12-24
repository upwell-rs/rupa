//! Casts to a type of one's own on a dialect that has no name for it.

use rupa_core::custom::{CustomKind, CustomType};
use rupa_core::{DialectId, SqlType};

use crate::RenderError;

/// The target of a cast to `ty` where `dialect` has no name for it: the
/// plain type a label is written as, `text`, for an enum, and the type of a
/// set's bits for a set. Arrays and composites are PostgreSQL's only.
pub(crate) fn unnamed(
    ty: &'static CustomType,
    dialect: DialectId,
    text: &'static str,
) -> Result<&'static str, RenderError> {
    match ty.kind {
        CustomKind::Enum { .. } => Ok(text),
        CustomKind::Set { .. } => Ok(match dialect {
            DialectId::Postgres => "bit(64)",
            DialectId::MySql => "UNSIGNED",
            _ => "INTEGER",
        }),
        CustomKind::Array { .. } => Err(RenderError::UnsupportedCast {
            ty: SqlType::Custom(ty),
            dialect,
            reason: "only PostgreSQL has array types",
        }),
        CustomKind::Composite { .. } => Err(RenderError::UnsupportedCast {
            ty: SqlType::Custom(ty),
            dialect,
            reason: "only PostgreSQL has composite types",
        }),
        _ => Err(RenderError::UnsupportedCast {
            ty: SqlType::Custom(ty),
            dialect,
            reason: "this version of rupa-sql does not know what the type stores",
        }),
    }
}
