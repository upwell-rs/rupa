//! What `#[derive(Entity)]` and `table!` write for a field's column, plus
//! checks used by the write-shape derives and by the models that write.
//!
//! A field is stored as its type says ([`TypedField`]), unless it is marked
//! `#[column(scalar)]` or `#[column(json)]`. [`JsonField`] gives the encoding
//! of the latter, in which an `Option`'s `None` is SQL `NULL`. Both are read in
//! constants that need a concrete type, which is why the derive rejects
//! generic entities.

use std::borrow::Cow;

use super::*;
use crate::custom::str_eq;
use crate::key::{IdArg, KeyError, KeyWriter};

pub(crate) use super::model_write::refers_with;
pub use super::model_write::{
    InsertsKey, KeyField, WriteKind, count_written, holds_field, insert_key, is_generated,
    is_supplied, optional_key, with_values, write_key_field, written_columns, written_fields,
    written_values,
};

/// How a field of type `Self` without an attribute is stored: as the type
/// says.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a column type",
    label = "not a column type",
    note = "to store it as a JSON document, make the field a `Json<{Self}>`, or mark it `#[column(json)]`",
    note = "to store an enum without data as its label, derive `EnumValue` for it",
    note = "to store a struct as a PostgreSQL composite type, derive `Composite` for it",
    note = "a `Vec` is a PostgreSQL array column when its element is an `ArrayElement`",
    note = "to store it as a value of its own, implement `ScalarColumn` for it"
)]
pub trait TypedField: Sized {
    /// Whether the field is a JSON column.
    const JSON: bool;

    /// The field's encoding, of the same kind.
    const ENCODING: Encoding<Self>;
}

impl<T: ScalarColumn> TypedField for T {
    const JSON: bool = matches!(T::KIND, StorageKind::Json);
    const ENCODING: Encoding<Self> = Encoding {
        kind: T::KIND,
        ..Encoding::of::<ScalarCodec<T>>()
    };
}

/// Tells whether `T` is an `Option`, also behind a type alias, which the
/// derive can't see: `<IsOption<T>>::ANSWER` is the inherent constant when it
/// is, and otherwise that of [`NotOption`].
pub struct IsOption<T>(PhantomData<fn() -> T>);

/// The answer of [`IsOption`] for a type that isn't an `Option`.
pub trait NotOption {
    /// `T` is not an `Option`.
    const ANSWER: bool = false;
}

impl<T> NotOption for IsOption<T> {}

impl<T> IsOption<Option<T>> {
    /// `T` is an `Option`.
    pub const ANSWER: bool = true;
}

/// The encoding of a `#[column(json)]` field of type `Self`, where `NULLABLE`
/// is whether `Self` is an `Option`, whose `None` is then SQL `NULL`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be stored in a JSON column",
    label = "not a type serde can write and read",
    note = "a `#[column(json)]` field's type must implement `Serialize + DeserializeOwned`"
)]
pub trait JsonField<const NULLABLE: bool>: Sized {
    /// The field's encoding.
    const ENCODING: Encoding<Self>;
}

impl<T: JsonColumn> JsonField<false> for T {
    const ENCODING: Encoding<Self> = Encoding::of::<JsonCodec<T>>();
}

impl<T: JsonColumn> JsonField<true> for Option<T> {
    const ENCODING: Encoding<Self> = Encoding::of::<NullableJsonCodec<T>>();
}

/// Whether `fields` are the entity's primary key fields, all of them and in
/// the order the entity declares them.
pub const fn is_id_fields(columns: &[ColumnMeta], fields: &[&str]) -> bool {
    let (mut i, mut matched) = (0, 0);
    while i < columns.len() {
        if columns[i].primary_key {
            if matched == fields.len() || !str_eq(columns[i].field, fields[matched]) {
                return false;
            }

            matched += 1;
        }

        i += 1;
    }

    matched == fields.len()
}

/// Compile-time check that a companion struct's field of type `T` matches
/// the entity field `Self` handles. Implemented for [`Column`] so a mismatch
/// reports this diagnostic.
///
/// A field of type `T` matches a `T` field, and so do its borrowed forms:
/// `&T`, `Cow<T>`, `&str` and `Cow<str>` for `String`, and `Option<&T>` or
/// `Option<&str>` for the nullable `Option<T>` and `Option<String>`. A
/// `Vec<u8>` or `Bytes` field matches every form of its bytes: either type, a
/// reference to one, `&[u8]` and `Cow<[u8]>`, and an `Option` of any for a
/// nullable one. Each writes its value borrowed where the column's encoding
/// allows.
#[diagnostic::on_unimplemented(
    message = "this field's type `{T}` does not match the entity's field",
    label = "expected the entity field's type",
    note = "the entity field is `{Self}`"
)]
pub trait FieldIs<T> {
    /// `value`, encoded as the entity field stores it, borrowed from it
    /// where the encoding allows.
    fn write<'v>(&self, value: &'v T) -> ValueRef<'v>;
}

impl<E, T, K> FieldIs<T> for Column<E, T, K> {
    fn write<'v>(&self, value: &'v T) -> ValueRef<'v> {
        self.encode_ref(value)
    }
}

/// A borrowed field value: `&'a T` for a `T` field.
impl<'a, E, T, K> FieldIs<&'a T> for Column<E, T, K> {
    fn write<'v>(&self, value: &'v &'a T) -> ValueRef<'v> {
        self.encode_ref(value)
    }
}

/// Borrowed text for a `String` field.
impl<'a, E> FieldIs<&'a str> for Column<E, String, Scalar> {
    fn write<'v>(&self, value: &'v &'a str) -> ValueRef<'v> {
        ValueRef::Text(value)
    }
}

/// A borrowed value, or none, for a nullable scalar field `Option<T>`.
impl<'a, E, T: ScalarColumn> FieldIs<Option<&'a T>> for Column<E, Option<T>, Scalar> {
    fn write<'v>(&self, value: &'v Option<&'a T>) -> ValueRef<'v> {
        match value {
            Some(value) => value.to_value_ref(),
            None => ValueRef::Null(self.sql_type()),
        }
    }
}

/// A borrowed document, or none, for a nullable JSON field `Option<T>`.
impl<'a, E, T: JsonColumn> FieldIs<Option<&'a T>> for Column<E, Option<T>, JsonKind> {
    fn write<'v>(&self, value: &'v Option<&'a T>) -> ValueRef<'v> {
        match value {
            Some(value) => ValueRef::Owned(JsonCodec::<T>::encode(value)),
            None => ValueRef::Null(self.sql_type()),
        }
    }
}

/// Borrowed text, or none, for an `Option<String>` field.
impl<'a, E> FieldIs<Option<&'a str>> for Column<E, Option<String>, Scalar> {
    fn write<'v>(&self, value: &'v Option<&'a str>) -> ValueRef<'v> {
        match value {
            Some(value) => ValueRef::Text(value),
            None => ValueRef::Null(self.sql_type()),
        }
    }
}

/// A value borrowed or owned, for a `T` field.
impl<'a, E, T: Clone, K> FieldIs<Cow<'a, T>> for Column<E, T, K> {
    fn write<'v>(&self, value: &'v Cow<'a, T>) -> ValueRef<'v> {
        self.encode_ref(value)
    }
}

/// Text borrowed or owned, for a `String` field.
impl<'a, E> FieldIs<Cow<'a, str>> for Column<E, String, Scalar> {
    fn write<'v>(&self, value: &'v Cow<'a, str>) -> ValueRef<'v> {
        ValueRef::Text(value)
    }
}

/// Fails to compile unless `column` handles a field of type `T`.
pub fn assert_field_type<T, C: FieldIs<T>>(_column: &C) {}

/// `value`, a companion struct's field of type `T`, encoded as `column`'s
/// entity field stores it and checked by [`FieldIs`]. When the check fails,
/// only that diagnostic is reported (not a second type mismatch).
pub fn write_ref<'v, T, C: FieldIs<T>>(column: &C, value: &'v T) -> ValueRef<'v> {
    column.write(value)
}

/// Writes `value`, a write shape's `#[id]` field, as the key part of
/// `column`'s id field: what the derived
/// [`Updatable::write_key`](crate::capability::Updatable::write_key) does
/// for each.
pub fn write_key_part<'k, E, T, K, S: IdArg<T> + ?Sized>(
    _column: &Column<E, T, K>,
    value: &'k S,
    key: &mut KeyWriter<'k>,
) -> Result<(), KeyError> {
    value.write_key(key)
}

/// Whether a foreign key column of `column` can hold the single id of the
/// relation described by `columns` and `ids`: the id column exists and has
/// the column's SQL type. A composite or missing id never matches.
pub const fn references_id_type(columns: &[ColumnMeta], ids: &[&str], column: &ColumnMeta) -> bool {
    if ids.len() != 1 {
        return false;
    }

    let mut i = 0;
    while i < columns.len() {
        if str_eq(columns[i].name, ids[0]) {
            return columns[i].sql_type.same(column.sql_type);
        }

        i += 1;
    }

    false
}

/// For an `Insertable` companion or a model that inserts: the error message
/// of the first field the entity requires on insert that `provided` lacks and
/// that no row a model inserts first supplies with its key (see
/// [`is_supplied`]). `required` pairs a field with its message. The generated
/// code panics with it in its own `const` item, so the error points at the
/// user's derive rather than into this function (or into `core`'s panic
/// machinery, whose source may not be installed).
pub const fn missing_insert_field(
    required: &'static [(&'static str, &'static str)],
    provided: &[&str],
    columns: &[ColumnMeta],
    links: &[&[(&str, &str)]],
) -> Option<&'static str> {
    let mut i = 0;

    while i < required.len() {
        let (field, message) = required[i];

        if !holds_field(provided, field) && !is_supplied(links, columns, field) {
            return Some(message);
        }

        i += 1;
    }

    None
}

/// A write shape's field taken from its entity's field `F`, borrowed: what
/// the `From<&'a Entity>` conversion of a `from` shape writes for each
/// field. Not public API.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be taken from the entity's `{F}` it borrows",
    label = "taken from the entity's field",
    note = "a shape converted from a borrowed entity borrows each field (`&'a T`, `&'a str`, `Option<&'a str>`, `Cow<'a, T>`) or copies it; an owned field needs `From<Entity>`, a shape without lifetimes"
)]
pub trait Lend<'a, F: ?Sized>: Sized {
    /// `field`, lent.
    fn lend(field: &'a F) -> Self;
}

/// A copy of the field.
impl<T: Copy> Lend<'_, T> for T {
    fn lend(field: &T) -> Self {
        *field
    }
}

/// The field, borrowed.
impl<'a, T> Lend<'a, T> for &'a T {
    fn lend(field: &'a T) -> Self {
        field
    }
}

/// Text borrowed from a `String` field.
impl<'a> Lend<'a, String> for &'a str {
    fn lend(field: &'a String) -> Self {
        field
    }
}

/// A nullable field, borrowed.
impl<'a, T> Lend<'a, Option<T>> for Option<&'a T> {
    fn lend(field: &'a Option<T>) -> Self {
        field.as_ref()
    }
}

/// Nullable text borrowed from an `Option<String>` field.
impl<'a> Lend<'a, Option<String>> for Option<&'a str> {
    fn lend(field: &'a Option<String>) -> Self {
        field.as_deref()
    }
}

/// The field, borrowed into a `Cow`.
impl<'a, T: Clone> Lend<'a, T> for Cow<'a, T> {
    fn lend(field: &'a T) -> Self {
        Cow::Borrowed(field)
    }
}

/// Text borrowed from a `String` field into a `Cow`.
impl<'a> Lend<'a, String> for Cow<'a, str> {
    fn lend(field: &'a String) -> Self {
        Cow::Borrowed(field)
    }
}

/// A write shape's field moved out of its entity's field `F`: what the
/// `From<Entity>` conversion of a `from` shape writes for each field. Not
/// public API.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be taken from the entity's `{F}`",
    label = "taken from the entity's field",
    note = "a shape converted from an owned entity has its fields' types, or `Vec<u8>` for `Bytes` and `Bytes` for `Vec<u8>`"
)]
pub trait Take<F>: Sized {
    /// `field`, moved.
    fn take(field: F) -> Self;
}

/// The field itself.
impl<T> Take<T> for T {
    fn take(field: T) -> Self {
        field
    }
}

/// The type and column handle of entity `Self`'s field whose name hashes
/// to `H`. `#[derive(Entity)]` and `table!` implement it for each field,
/// so a write shape or filter with type parameters can bound its generic
/// fields by the entity field's type, which the derive can't name itself.
/// Not public API.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no field named like this one",
    label = "no field of `{Self}` has this name",
    note = "a write shape's or filter's field is named like the entity field it writes or compares"
)]
pub trait FieldColumn<const H: u64> {
    /// The field's type.
    type Value;

    /// The field's column handle.
    type Column;
}
