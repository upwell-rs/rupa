//! Typed JSON documents.

use std::ops::{Deref, DerefMut};

use serde::de::{Deserialize, Deserializer};
use serde::{Serialize, Serializer};

use super::{ScalarColumn, SqlType, Value};
use crate::column::{JsonColumn, StorageKind};
use crate::error::DecodeError;

/// A JSON document of type `T`, stored as a column of type
/// [`ColumnType::Json`](crate::schema::ColumnType::Json): `JSONB` on
/// PostgreSQL, `JSON` on MySQL and `TEXT` on SQLite.
///
/// A field says that it is a JSON column in one of two ways: its type is
/// `Json<T>`, or it is a `T` marked `#[column(json)]`. Both make the same
/// column, with the same JSON paths, indexes and operator classes, such as
/// `Gin` and PostgreSQL's `JsonbPathOps` (`rupa_migrate::postgres`).
/// `Option<Json<T>>` stores `None` as SQL `NULL` and `Json<Option<T>>`
/// stores it as JSON `null`.
///
/// `Json<T>` also works where a [`ScalarColumn`] is expected: a literal
/// table (`schema::column::<Json<Prefs>>("prefs")`), a bound value or an
/// expression result.
///
/// It is not [`Comparable`](super::Comparable): each dialect compares a
/// document differently (`jsonb` equality, bytes, serialized text), so its
/// columns take `is_null`/`is_not_null` but no comparison or ordering.
///
/// It is a smart pointer to the document: it derefs to `T`, mutably too, and
/// has [`AsRef<T>`](AsRef) and [`AsMut<T>`](AsMut). As with [`Box`],
/// `.as_ref()` borrows the document itself, so a `Json<Option<T>>` gives an
/// `&Option<T>`.
///
/// Serde sees through the wrapper: `Json<T>` serializes as `T`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Json<T>(pub T);

impl<T> Json<T> {
    /// The document.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> From<T> for Json<T> {
    fn from(document: T) -> Self {
        Self(document)
    }
}

impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Json<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> AsRef<T> for Json<T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

impl<T> AsMut<T> for Json<T> {
    fn as_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Serialize> Serialize for Json<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Json<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self)
    }
}

impl<T: JsonColumn> ScalarColumn for Json<T> {
    type Base = Self;
    const SQL_TYPE: SqlType = SqlType::Json;
    const KIND: StorageKind = StorageKind::Json;

    fn to_value(&self) -> Value {
        // Serialization into `serde_json::Value` fails only for maps with
        // non-string keys or a failing custom `Serialize` impl: a programming error.
        Value::Json(serde_json::to_value(&self.0).expect("JSON column value failed to serialize"))
    }

    fn from_value(v: Value) -> Result<Self, DecodeError> {
        match v {
            Value::Json(json) => serde_json::from_value(json)
                .map(Self)
                .map_err(DecodeError::from),
            other => Err(DecodeError::type_mismatch(SqlType::Json, &other)),
        }
    }
}

#[cfg(test)]
mod tests;
