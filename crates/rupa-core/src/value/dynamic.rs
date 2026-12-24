//! [`Value`], a value of any type a column has.

use bytes::Bytes;

use super::SqlType;
use crate::custom::{ArrayValue, CompositeValue, CustomType, EnumLabel, LabelSet};

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
/// A runtime value: a bound parameter, or a decoded column.
pub enum Value {
    /// A typed null: drivers need a type for otherwise unannotated parameters.
    Null(SqlType),
    /// A boolean.
    Bool(bool),
    /// A 16-bit integer.
    I16(i16),
    /// A 32-bit integer.
    I32(i32),
    /// A 64-bit integer.
    I64(i64),
    /// A 32-bit float.
    F32(f32),
    /// A 64-bit float.
    F64(f64),
    /// Text.
    Text(String),
    /// Bytes. A `Vec<u8>` converts into them and, unless they are shared,
    /// back again without copying its buffer.
    Bytes(Bytes),
    #[cfg(feature = "uuid")]
    /// A UUID.
    Uuid(uuid::Uuid),
    #[cfg(feature = "chrono")]
    /// A calendar date.
    Date(chrono::NaiveDate),
    #[cfg(feature = "chrono")]
    /// A time of day.
    Time(chrono::NaiveTime),
    #[cfg(feature = "chrono")]
    /// A date and time without a time zone.
    Timestamp(chrono::NaiveDateTime),
    #[cfg(feature = "chrono")]
    /// An instant in UTC.
    TimestampTz(chrono::DateTime<chrono::Utc>),
    /// A JSON document.
    Json(serde_json::Value),
    #[cfg(feature = "decimal")]
    /// An exact decimal. Its scale is the column's: SQLite stores the
    /// mantissa at that scale as an integer.
    Decimal(rust_decimal::Decimal),
    /// A label of an enum column.
    Enum(EnumLabel),
    /// A value of a composite column: one value per field.
    Composite(CompositeValue),
    /// A value of an array column: one value per element.
    Array(ArrayValue),
    /// A value of a set column: the enum labels it holds.
    Set(LabelSet),
}

impl Value {
    /// The integer `n` as the integer type `want`, if it fits: what a
    /// driver reads a column or a field of any integer width as. Any other
    /// `want` is an `I64`.
    pub fn narrowed(n: i64, want: SqlType) -> Option<Self> {
        match want {
            SqlType::I16 => i16::try_from(n).ok().map(Value::I16),
            SqlType::I32 => i32::try_from(n).ok().map(Value::I32),
            _ => Some(Value::I64(n)),
        }
    }

    /// The SQL type of this value (of the `NULL` for a typed null).
    pub fn sql_type(&self) -> SqlType {
        match self {
            Value::Null(ty) => *ty,
            Value::Bool(_) => SqlType::Bool,
            Value::I16(_) => SqlType::I16,
            Value::I32(_) => SqlType::I32,
            Value::I64(_) => SqlType::I64,
            Value::F32(_) => SqlType::F32,
            Value::F64(_) => SqlType::F64,
            Value::Text(_) => SqlType::Text,
            Value::Bytes(_) => SqlType::Bytes,
            #[cfg(feature = "uuid")]
            Value::Uuid(_) => SqlType::Uuid,
            #[cfg(feature = "chrono")]
            Value::Date(_) => SqlType::Date,
            #[cfg(feature = "chrono")]
            Value::Time(_) => SqlType::Time,
            #[cfg(feature = "chrono")]
            Value::Timestamp(_) => SqlType::Timestamp,
            #[cfg(feature = "chrono")]
            Value::TimestampTz(_) => SqlType::TimestampTz,
            Value::Json(_) => SqlType::Json,
            #[cfg(feature = "decimal")]
            Value::Decimal(_) => SqlType::Decimal,
            Value::Enum(label) => SqlType::Custom(label.ty()),
            Value::Composite(composite) => SqlType::Custom(composite.ty()),
            Value::Array(array) => SqlType::Custom(array.ty()),
            Value::Set(set) => SqlType::Custom(set.ty()),
        }
    }

    /// The type of one's own this value is of: an enum's for a label, a
    /// composite's for a composite value, an array's for an array, a set's
    /// for a set. Not for a `NULL`.
    pub fn custom_type(&self) -> Option<&'static CustomType> {
        match self {
            Value::Enum(label) => Some(label.ty()),
            Value::Composite(composite) => Some(composite.ty()),
            Value::Array(array) => Some(array.ty()),
            Value::Set(set) => Some(set.ty()),
            _ => None,
        }
    }

    /// Whether this is a (typed) `NULL`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null(_))
    }
}
