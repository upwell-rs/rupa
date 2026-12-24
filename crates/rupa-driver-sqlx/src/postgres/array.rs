//! Arrays on sqlx, in PostgreSQL's binary format.
//!
//! Writing: the server checks the element type in a value exactly, and sqlx
//! declares each parameter's type. A built-in element is known by its oid; a
//! named type's oid is read from the catalog once per connection, before
//! the first value of it is bound, and the array is declared by sqlx as the
//! array of that name. Each element is written as a composite's field of
//! its type is.
//!
//! Reading: sqlx's own array decoder reads each element by the type the
//! server describes, as a composite's fields are read, and the elements are
//! converted to the Rust element type. An array of more than one dimension
//! is refused before.

use rupa_core::custom::{ArrayValue, CustomKind, CustomType};
use rupa_core::schema::ColumnType;
use rupa_core::{RowError, SqlType, Value};
use sqlx::encode::IsNull;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgArgumentBuffer, PgRow, PgTypeInfo};
use sqlx::{Encode, Postgres, Row as _, Type, ValueRef as _};

use super::composite::{Decoded, WriteError, field_value, write_field};
use crate::backend::BoxDynError;
use crate::composites::{Composites, Field, FieldKind};
use crate::rows::driver;

/// The oids of a built-in element type and of its array type.
#[derive(Debug, Clone, Copy)]
struct Builtin {
    element: u32,
    array: u32,
}

/// The built-in type of the elements of a `column` array, whose element is
/// read as `element`: text for an enum that names no type. `None` for a
/// named type of one's own.
fn builtin(column: ColumnType, element: SqlType) -> Option<Builtin> {
    let (element, array) = match (column, element) {
        (ColumnType::VarChar(_), _) => (1043, 1015),
        (ColumnType::Json, _) | (_, SqlType::Json) => (3802, 3807),
        (_, SqlType::Bool) => (16, 1000),
        (_, SqlType::I16) => (21, 1005),
        (_, SqlType::I32) => (23, 1007),
        (_, SqlType::I64) => (20, 1016),
        (_, SqlType::F32) => (700, 1021),
        (_, SqlType::F64) => (701, 1022),
        (_, SqlType::Text) => (25, 1009),
        (_, SqlType::Bytes) => (17, 1001),
        (_, SqlType::Uuid) => (2950, 2951),
        (_, SqlType::Date) => (1082, 1182),
        (_, SqlType::Time) => (1083, 1183),
        (_, SqlType::Timestamp) => (1114, 1115),
        (_, SqlType::TimestampTz) => (1184, 1185),
        (_, SqlType::Decimal) => (1700, 1231),
        (_, SqlType::Custom(custom)) if custom.name.is_none() => (25, 1009),
        (_, SqlType::Custom(_)) => return None,
    };

    Some(Builtin { element, array })
}

/// The array type `ty`'s element and column.
fn parts(ty: &CustomType) -> (SqlType, ColumnType) {
    match ty.kind {
        CustomKind::Array { element, column } => (element, column),
        _ => unreachable!("an array parameter is of an array type"),
    }
}

/// An array, or a `NULL` of an array type, bound as its PostgreSQL type.
pub(super) struct Param<'a> {
    pub(super) ty: &'static CustomType,
    pub(super) value: Option<&'a ArrayValue>,
    pub(super) composites: &'a Composites,
}

impl Type<Postgres> for Param<'_> {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_name("anyarray")
    }
}

impl Encode<'_, Postgres> for Param<'_> {
    fn encode_by_ref(&self, out: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        match self.value {
            Some(value) => write(value, self.composites, out),
            None => Ok(IsNull::Yes),
        }
    }

    fn produces(&self) -> Option<PgTypeInfo> {
        let (element, column) = parts(self.ty);

        Some(match (builtin(column, element), element) {
            (Some(builtin), _) => PgTypeInfo::with_oid(Oid(builtin.array)),
            (
                None,
                SqlType::Custom(CustomType {
                    name: Some(name), ..
                }),
            ) => PgTypeInfo::array_of(name.quoted()),
            (None, _) => unreachable!("only a named type of one's own has no built-in oid"),
        })
    }
}

/// Writes `value` in one dimension: a parameter's value or a composite's
/// field.
pub(super) fn write(
    value: &ArrayValue,
    composites: &Composites,
    out: &mut PgArgumentBuffer,
) -> Result<IsNull, BoxDynError> {
    let field = element(value.ty(), composites)?;
    let elements = value.elements();

    out.extend_from_slice(&i32::from(!elements.is_empty()).to_be_bytes());
    out.extend_from_slice(&i32::from(elements.iter().any(Value::is_null)).to_be_bytes());
    out.extend_from_slice(&field.oid.to_be_bytes());

    if !elements.is_empty() {
        out.extend_from_slice(&i32::try_from(elements.len())?.to_be_bytes());
        out.extend_from_slice(&1_i32.to_be_bytes());
    }

    for element in elements {
        let at = out.len();

        out.extend_from_slice(&0_i32.to_be_bytes());

        let len = match write_field(element, &field, composites, out)? {
            IsNull::Yes => -1,
            IsNull::No => i32::try_from(out.len() - at - 4)?,
        };

        out[at..at + 4].copy_from_slice(&len.to_be_bytes());
    }

    Ok(IsNull::No)
}

/// The element type of the array type `ty`, as a field of a composite of it
/// would be.
fn element(ty: &CustomType, composites: &Composites) -> Result<Field, BoxDynError> {
    let (element, column) = parts(ty);

    if let Some(builtin) = builtin(column, element) {
        return Ok(Field {
            oid: builtin.element,
            base: builtin.element,
            kind: FieldKind::Other,
        });
    }

    let SqlType::Custom(
        custom @ CustomType {
            name: Some(name), ..
        },
    ) = element
    else {
        unreachable!("only a named type of one's own has no built-in oid")
    };
    let oid = composites.oid(custom).ok_or(WriteError::Missing(*name))?;

    Ok(Field {
        oid,
        base: oid,
        kind: match custom.is_composite() {
            true => FieldKind::Composite,
            false => FieldKind::Enum,
        },
    })
}

/// The dimensions of `bytes`, an array in the binary format, when it has
/// more than one, which no `Vec` holds.
pub(super) fn too_many_dimensions(bytes: &[u8]) -> Option<u32> {
    let dimensions = bytes
        .first_chunk::<4>()
        .map_or(0, |n| i32::from_be_bytes(*n));

    u32::try_from(dimensions).ok().filter(|n| *n > 1)
}

/// Reads column `index`, an array of `ty`, in one dimension.
pub(super) fn read(row: &PgRow, index: usize, ty: &'static CustomType) -> Result<Value, RowError> {
    let want = SqlType::Custom(ty);
    let raw = row.try_get_raw(index).map_err(driver(index, want))?;

    if raw.is_null() {
        return Ok(Value::Null(want));
    }

    if let Some(dimensions) = raw.as_bytes().ok().and_then(too_many_dimensions) {
        return Err(RowError::dimensions(index, dimensions));
    }

    let decoded: Vec<Decoded> = row.try_get(index).map_err(driver(index, want))?;

    field_value(Decoded::Array(decoded), want).map_err(|e| RowError::read(index, want, e))
}
