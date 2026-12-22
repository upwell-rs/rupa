//! Runtime values. A [`Value`] is the only way data enters a query: the IR
//! holds values only in its parameter nodes (such as
//! [`ExprNode::Value`](crate::ir::ExprNode::Value)), and renderers always
//! emit them as bound parameters.

mod borrowed;
mod json;

use bytes::Bytes;

use crate::column::StorageKind;
use crate::custom::{ArrayValue, CompositeValue, CustomType, EnumLabel, LabelSet};
use crate::error::DecodeError;
use crate::schema::ColumnType;

pub use borrowed::ValueRef;
pub use json::Json;

/// SQL-level type tag. Used for typed nulls, casts and as a decode hint for drivers.
/// Deliberately exhaustive so every renderer and driver must map new variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SqlType {
    /// `boolean`.
    Bool,
    /// `smallint`.
    I16,
    /// `integer`.
    I32,
    /// `bigint`.
    I64,
    /// `real`.
    F32,
    /// `double precision`.
    F64,
    /// `text`.
    Text,
    /// `bytea` / `BLOB`.
    Bytes,
    /// `uuid` (text in dialects without one).
    Uuid,
    /// `date`.
    Date,
    /// `time` (without time zone).
    Time,
    /// `timestamp` (without time zone).
    Timestamp,
    /// `timestamptz`: an instant, stored in UTC.
    TimestampTz,
    /// `jsonb` / `JSON` / JSON text.
    Json,
    /// `numeric` / `DECIMAL`: an exact decimal (a scaled `INTEGER` in
    /// SQLite).
    Decimal,
    /// A type of one's own, such as an enum column's.
    Custom(&'static CustomType),
}

impl SqlType {
    /// The cargo feature values of this type need (`"chrono"`, `"uuid"`), if
    /// any.
    pub const fn feature(self) -> Option<&'static str> {
        match self {
            SqlType::Uuid => Some("uuid"),
            SqlType::Date | SqlType::Time | SqlType::Timestamp | SqlType::TimestampTz => {
                Some("chrono")
            }
            SqlType::Decimal => Some("decimal"),
            _ => None,
        }
    }

    /// `self == other`, usable in constants.
    pub(crate) const fn same(self, other: Self) -> bool {
        match (self, other) {
            (SqlType::Custom(ty), SqlType::Custom(other)) => ty.same(other),
            _ => self.tag() == other.tag(),
        }
    }

    /// A number for the variant, whatever it holds: a part of a statement
    /// cache's key. Not public API.
    #[doc(hidden)]
    pub const fn tag(self) -> u8 {
        match self {
            SqlType::Bool => 0,
            SqlType::I16 => 1,
            SqlType::I32 => 2,
            SqlType::I64 => 3,
            SqlType::F32 => 4,
            SqlType::F64 => 5,
            SqlType::Text => 6,
            SqlType::Bytes => 7,
            SqlType::Uuid => 8,
            SqlType::Date => 9,
            SqlType::Time => 10,
            SqlType::Timestamp => 11,
            SqlType::TimestampTz => 12,
            SqlType::Json => 13,
            SqlType::Decimal => 14,
            SqlType::Custom(_) => 15,
        }
    }
}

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

/// Marker + codec for the types that are columns by themselves.
///
/// A field whose type implements this needs no attribute. Any other type is
/// stored as a JSON document, and says so: as [`Json<T>`], which implements
/// this too, or with `#[column(json)]` on the field.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a column type",
    label = "not a column type",
    note = "to store it as a JSON document, make the type `Json<{Self}>`, or mark the entity's field `#[column(json)]`",
    note = "to store an enum without data as its label, derive `EnumValue` for it",
    note = "to store a struct as a PostgreSQL composite type, derive `Composite` for it",
    note = "a `Vec` is a PostgreSQL array column when its element is an `ArrayElement`",
    note = "to store it as a value of its own, implement `ScalarColumn` for it"
)]
pub trait ScalarColumn: Sized + 'static {
    /// The non-nullable type underneath: `i64` for both `i64` and `Option<i64>`.
    /// Comparisons accept values of the base type.
    type Base: ScalarColumn;
    /// The SQL type values are bound and decoded as.
    const SQL_TYPE: SqlType;
    /// Whether the type admits `NULL` (`Option<T>`).
    const NULLABLE: bool = false;
    /// The column type a schema declares: [`SQL_TYPE`](Self::SQL_TYPE),
    /// unless the type carries a length (`VarChar<N>`, `VarBinary<N>`, `[u8; N]`)
    /// or a precision (`Decimal<P, S>`).
    const COLUMN_TYPE: ColumnType = ColumnType::from_sql(Self::SQL_TYPE);
    /// The kind of column a field of this type is: scalar, which takes the
    /// operations of [`ExprOps`](crate::ExprOps), or JSON, which takes JSON
    /// paths. Only [`Json<T>`] and an `Option` of it are JSON.
    const KIND: StorageKind = StorageKind::Scalar;
    /// The value to bind.
    fn to_value(&self) -> Value;
    /// Decodes a column value.
    fn from_value(v: Value) -> Result<Self, DecodeError>;

    /// The value to bind, borrowed where it can be: what a prepared
    /// statement binds per call. Defaults to [`to_value`](Self::to_value)'s
    /// value; text and byte types lend theirs.
    fn to_value_ref(&self) -> ValueRef<'_> {
        ValueRef::Owned(self.to_value())
    }

    /// The value to bind, made from an owned one: what an operand or a raw
    /// SQL parameter given by value becomes. Defaults to
    /// [`to_value`](Self::to_value); text and byte types move theirs.
    fn into_value(self) -> Value {
        self.to_value()
    }
}

/// A scalar type whose bound values compare equal the same way on every
/// dialect, so its columns and expressions take
/// [`ExprOps`](crate::ExprOps)'s equality tests (`eq`, `ne`, `in_`,
/// `not_in`, `like`) and orderings (`asc`, `desc`). Range comparisons
/// (`lt`, `ge`, ..) need [`Ordered`] too. `IS NULL` needs only
/// [`ScalarColumn`].
///
/// It is implemented for the base type ([`ScalarColumn::Base`]), which
/// covers `Option<T>` too. Every built-in scalar is comparable except
/// [`Json<T>`]: a document compares as `jsonb` on PostgreSQL, as bytes on
/// MySQL and as its serialized text on SQLite, so the same comparison would
/// answer differently. A type of your own opts in with
/// `impl Comparable for MyType {}` once its values compare as intended on
/// the dialects it targets.
#[diagnostic::on_unimplemented(
    message = "`{Self}` values cannot be compared or ordered in SQL",
    note = "JSON documents compare differently on each dialect; test them with `is_null`/`is_not_null`, or compare a path into the document",
    note = "a scalar type of your own opts in with an empty `impl Comparable for ..` block"
)]
pub trait Comparable: ScalarColumn {}

/// A [`Comparable`] type whose values order the same way on every dialect,
/// so its columns and expressions take [`ExprOps`](crate::ExprOps)'s range
/// comparisons (`lt`, `le`, `gt`, `ge`).
///
/// Every built-in comparable scalar is ordered. An enum column is not: it
/// orders by declaration on PostgreSQL's enum types and MySQL, and by its
/// text elsewhere, so a range filter would keep different rows per engine.
/// A type of your own opts in with `impl Ordered for MyType {}` once its
/// values order as intended on the dialects it targets.
#[diagnostic::on_unimplemented(
    message = "`{Self}` values have no order every dialect shares",
    note = "range comparisons (`lt`, `le`, `gt`, `ge`) need an order every dialect shares; enum columns order by declaration on some engines and by text on others, and only PostgreSQL orders composite columns",
    note = "a scalar type of your own opts in with an empty `impl Ordered for ..` block"
)]
pub trait Ordered: Comparable {}

/// A text type: [`String`] or bounded [`VarChar<N>`](crate::VarChar).
///
/// Text DSL functions such as `lower` and `upper` give back the text type
/// they were given, so a function of a `VarChar<N>` column keeps its length
/// in its type and indexes where unbounded text is refused. Text of any type
/// casts to `VarChar<N>` with [`ExprOps::cast`](crate::ExprOps::cast).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not text",
    note = "text functions and text casts take `String` or `VarChar<N>`"
)]
pub trait Text: ScalarColumn<Base = Self> + Ordered {}

impl Text for String {}

macro_rules! scalar {
    (@ref $value:ident, $variant:ident) => {
        ValueRef::Owned(Value::$variant($value.clone()))
    };
    (@ref $value:ident, $variant:ident, copy) => {
        ValueRef::$variant(*$value)
    };
    (@ref $value:ident, $variant:ident, lend) => {
        ValueRef::$variant($value)
    };
    ($($(#[$m:meta])* $t:ty => $variant:ident $(by $how:ident)?),* $(,)?) => {$(
        $(#[$m])*
        impl Comparable for $t {}

        $(#[$m])*
        impl Ordered for $t {}

        $(#[$m])*
        impl ScalarColumn for $t {
            type Base = $t;
            const SQL_TYPE: SqlType = SqlType::$variant;
            fn to_value(&self) -> Value {
                Value::$variant(self.clone().into())
            }
            fn from_value(v: Value) -> Result<Self, DecodeError> {
                match v {
                    Value::$variant(x) => Ok(x.into()),
                    other => Err(DecodeError::type_mismatch(SqlType::$variant, &other)),
                }
            }
            fn to_value_ref(&self) -> ValueRef<'_> {
                let value = self;

                scalar!(@ref value, $variant $(, $how)?)
            }
            fn into_value(self) -> Value {
                Value::$variant(self.into())
            }
        }
    )*};
}

scalar! {
    bool => Bool by copy,
    i16 => I16 by copy,
    i32 => I32 by copy,
    i64 => I64 by copy,
    f32 => F32 by copy,
    f64 => F64 by copy,
    String => Text by lend,
    Vec<u8> => Bytes by lend,
    Bytes => Bytes by lend,
    #[cfg(feature = "uuid")] uuid::Uuid => Uuid,
    #[cfg(feature = "chrono")] chrono::NaiveDate => Date,
    #[cfg(feature = "chrono")] chrono::NaiveTime => Time,
    #[cfg(feature = "chrono")] chrono::NaiveDateTime => Timestamp,
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc> => TimestampTz,
}

/// `None` is SQL `NULL`. A document that is JSON `null` reads as `None` too,
/// unless `T` itself reads it, as for a field marked `#[column(json)]`.
impl<T: ScalarColumn> ScalarColumn for Option<T> {
    type Base = T::Base;
    const SQL_TYPE: SqlType = T::SQL_TYPE;
    const NULLABLE: bool = true;
    const COLUMN_TYPE: ColumnType = T::COLUMN_TYPE;
    const KIND: StorageKind = T::KIND;
    fn to_value(&self) -> Value {
        match self {
            Some(v) => v.to_value(),
            None => Value::Null(T::SQL_TYPE),
        }
    }
    fn from_value(v: Value) -> Result<Self, DecodeError> {
        match v {
            Value::Null(_) => Ok(None),
            v @ Value::Json(serde_json::Value::Null) if matches!(T::KIND, StorageKind::Json) => {
                Ok(T::from_value(v).ok())
            }
            v => T::from_value(v).map(Some),
        }
    }
    fn to_value_ref(&self) -> ValueRef<'_> {
        match self {
            Some(v) => v.to_value_ref(),
            None => ValueRef::Null(T::SQL_TYPE),
        }
    }
    fn into_value(self) -> Value {
        match self {
            Some(v) => v.into_value(),
            None => Value::Null(T::SQL_TYPE),
        }
    }
}

#[cfg(test)]
mod tests;
