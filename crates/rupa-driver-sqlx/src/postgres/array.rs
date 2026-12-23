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
use rupa_sql::wire::{array_header, begin_value, end_value};
use sqlx::encode::IsNull;
use sqlx::postgres::types::Oid as PgOid;
use sqlx::postgres::{PgArgumentBuffer, PgRow, PgTypeInfo};
use sqlx::{Encode, Postgres, Row as _, Type, ValueRef as _};

use super::composite::{Decoded, WriteError, field_value, write_field};
use super::oid::Oid;
use crate::backend::BoxDynError;
use crate::composites::{Composites, Field, FieldKind};
use crate::rows::driver;

/// The oids of a built-in element type and of its array type.
#[derive(Debug, Clone, Copy)]
struct Builtin {
    element: Oid,
    array: Oid,
}

/// The built-in type of the elements of a `column` array, whose element is
/// read as `element`: text for an enum that names no type. `None` for a
/// named type of one's own.
fn builtin(column: ColumnType, element: SqlType) -> Option<Builtin> {
    let (element, array) = match (column, element) {
        (ColumnType::VarChar(_), _) => (Oid::Varchar, Oid::VarcharArray),
        (ColumnType::Json, _) | (_, SqlType::Json) => (Oid::Jsonb, Oid::JsonbArray),
        (_, SqlType::Bool) => (Oid::Bool, Oid::BoolArray),
        (_, SqlType::I16) => (Oid::Int2, Oid::Int2Array),
        (_, SqlType::I32) => (Oid::Int4, Oid::Int4Array),
        (_, SqlType::I64) => (Oid::Int8, Oid::Int8Array),
        (_, SqlType::F32) => (Oid::Float4, Oid::Float4Array),
        (_, SqlType::F64) => (Oid::Float8, Oid::Float8Array),
        (_, SqlType::Text) => (Oid::Text, Oid::TextArray),
        (_, SqlType::Bytes) => (Oid::Bytea, Oid::ByteaArray),
        (_, SqlType::Uuid) => (Oid::Uuid, Oid::UuidArray),
        (_, SqlType::Date) => (Oid::Date, Oid::DateArray),
        (_, SqlType::Time) => (Oid::Time, Oid::TimeArray),
        (_, SqlType::Timestamp) => (Oid::Timestamp, Oid::TimestampArray),
        (_, SqlType::TimestampTz) => (Oid::Timestamptz, Oid::TimestamptzArray),
        (_, SqlType::Decimal) => (Oid::Numeric, Oid::NumericArray),
        (_, SqlType::Custom(custom)) if custom.name.is_none() => (Oid::Text, Oid::TextArray),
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
            (Some(builtin), _) => PgTypeInfo::with_oid(PgOid(builtin.array as u32)),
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

    array_header(
        &mut **out,
        field.oid,
        elements.len(),
        elements.iter().any(Value::is_null),
    )?;

    for element in elements {
        let at = begin_value(&mut **out);
        let null = matches!(write_field(element, &field, composites, out)?, IsNull::Yes);

        end_value(out, at, null)?;
    }

    Ok(IsNull::No)
}

/// The element type of the array type `ty`, as a field of a composite of it
/// would be.
fn element(ty: &CustomType, composites: &Composites) -> Result<Field, BoxDynError> {
    let (element, column) = parts(ty);

    if let Some(builtin) = builtin(column, element) {
        return Ok(Field {
            oid: builtin.element as u32,
            base: builtin.element as u32,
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
