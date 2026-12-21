//! Typed JSON documents.

use std::borrow::{Borrow, BorrowMut};
use std::cmp::Ordering;
use std::fmt;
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
/// lends it through [`AsRef`], [`AsMut`], [`Borrow`] and [`BorrowMut`]. It
/// prints, compares (with a plain `T` on its right too), iterates, collects
/// and extends as `T` does, and [`into_inner`](Self::into_inner) gives the
/// document back. As with [`Box`], `.as_ref()` borrows the document itself,
/// so a `Json<Option<T>>` gives an `&Option<T>`.
///
/// ```
/// use rupa_core::Json;
///
/// let mut tags: Json<Vec<String>> = Json(vec!["new".into()]);
///
/// tags.push("sale".into());
///
/// for tag in &tags {
///     println!("{tag}");
/// }
///
/// assert_eq!(tags, vec!["new".to_owned(), "sale".to_owned()]);
///
/// let tags = tags.into_inner();
///
/// assert_eq!(tags.len(), 2);
/// ```
///
/// Serde sees through the wrapper: `Json<T>` serializes as `T`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Json<T>(pub T);

impl<T> Json<T> {
    /// The document, by value. This is the way back to a `T`: Rust's orphan
    /// rule allows no `From<Json<T>>` for every `T`.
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

/// Sound because the derived `Eq`, `Ord` and `Hash` are those of `T`.
impl<T> Borrow<T> for Json<T> {
    fn borrow(&self) -> &T {
        &self.0
    }
}

impl<T> BorrowMut<T> for Json<T> {
    fn borrow_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: fmt::Display> fmt::Display for Json<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: PartialEq> PartialEq<T> for Json<T> {
    fn eq(&self, document: &T) -> bool {
        self.0 == *document
    }
}

impl<T: PartialOrd> PartialOrd<T> for Json<T> {
    fn partial_cmp(&self, document: &T) -> Option<Ordering> {
        self.0.partial_cmp(document)
    }
}

impl<T: IntoIterator> IntoIterator for Json<T> {
    type Item = T::Item;
    type IntoIter = T::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Json<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&self.0).into_iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Json<T>
where
    &'a mut T: IntoIterator,
{
    type Item = <&'a mut T as IntoIterator>::Item;
    type IntoIter = <&'a mut T as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        (&mut self.0).into_iter()
    }
}

impl<A, T: FromIterator<A>> FromIterator<A> for Json<T> {
    fn from_iter<I: IntoIterator<Item = A>>(items: I) -> Self {
        Self(T::from_iter(items))
    }
}

impl<A, T: Extend<A>> Extend<A> for Json<T> {
    fn extend<I: IntoIterator<Item = A>>(&mut self, items: I) {
        self.0.extend(items);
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
