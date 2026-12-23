//! [`ScalarColumn`], the types that are columns by themselves, and its
//! implementations.

use bytes::Bytes;

use super::{Comparable, Ordered, SqlType, Value, ValueRef};
use crate::column::StorageKind;
use crate::error::DecodeError;
use crate::schema::ColumnType;

/// Marker + codec for the types that are columns by themselves.
///
/// A field whose type implements this needs no attribute. Any other type is
/// stored as a JSON document, and says so: as [`Json<T>`](crate::Json), which implements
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
    /// paths. Only [`Json<T>`](crate::Json) and an `Option` of it are JSON.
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
