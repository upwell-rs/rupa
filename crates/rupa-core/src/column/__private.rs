//! Compile-time codec selection for `#[derive(Entity)]`, plus checks used by
//! the write-shape derives.
//!
//! For each field type `T` the derive evaluates, in a constant:
//! 1. `<ScalarSelect<T>>::ENCODING`: `Some` when `T: ScalarColumn`;
//! 2. `<NullableJsonSelect<T>>::ENCODING`: `Some` when `T = Option<U>` with
//!    `U: JsonColumn` (`None` is SQL `NULL`, not JSON `null`);
//! 3. `<JsonSelect<T>>::ENCODING`: `Some` when `T: JsonColumn`;
//!
//! and [`select_encoding`] takes the first `Some`. Each selector has an inherent
//! constant that only exists when its bound holds; otherwise path resolution
//! falls back to the `None` of a blanket trait impl. That only decides for
//! concrete types, which is why the derive rejects generic entities.

use std::borrow::Cow;

use super::*;
use crate::key::{IdArg, KeyError, KeyWriter};

/// Picks the scalar encoding of `T`, if it has one.
pub struct ScalarSelect<T>(PhantomData<fn() -> T>);

/// Picks the nullable JSON encoding of `T`, if it has one.
pub struct NullableJsonSelect<T>(PhantomData<fn() -> T>);

/// Picks the JSON encoding of `T`, if it has one.
pub struct JsonSelect<T>(PhantomData<fn() -> T>);

/// The fallback of every selector: no encoding.
pub trait NoEncoding<T> {
    /// The selector's bound does not hold.
    const ENCODING: Option<Encoding<T>> = None;
}

impl<T> NoEncoding<T> for ScalarSelect<T> {}

impl<T> NoEncoding<T> for NullableJsonSelect<T> {}

impl<T> NoEncoding<T> for JsonSelect<T> {}

impl<T: ScalarColumn> ScalarSelect<T> {
    /// `T` is a scalar column.
    pub const ENCODING: Option<Encoding<T>> = Some(Encoding::of::<ScalarCodec<T>>());
}

impl<U: JsonColumn> NullableJsonSelect<Option<U>> {
    /// `Option<U>` of a JSON type.
    pub const ENCODING: Option<Encoding<Option<U>>> = Some(Encoding::of::<NullableJsonCodec<U>>());
}

impl<T: JsonColumn> JsonSelect<T> {
    /// `T` is a JSON document.
    pub const ENCODING: Option<Encoding<T>> = Some(Encoding::of::<JsonCodec<T>>());
}

/// The first available encoding, in selector order, or `None` when the type
/// can be stored neither way.
pub const fn select_encoding<T>(
    scalar: Option<Encoding<T>>,
    nullable_json: Option<Encoding<T>>,
    json: Option<Encoding<T>>,
) -> Option<Encoding<T>> {
    match (scalar, nullable_json, json) {
        (Some(encoding), _, _) | (None, Some(encoding), _) | (None, None, Some(encoding)) => {
            Some(encoding)
        }
        (None, None, None) => None,
    }
}

/// Whether the selected encoding stores JSON; `false` when none was selected,
/// so only the handle's value reports the unstorable type.
pub const fn is_json_encoding<T>(encoding: Option<Encoding<T>>) -> bool {
    match encoding {
        Some(encoding) => encoding.is_json(),
        None => false,
    }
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
/// `&T`, `Cow<T>`, `&str` and `Cow<str>` for `String`, `&[u8]` and
/// `Cow<[u8]>` for `Vec<u8>`, and `Option<&T>`, `Option<&str>` or
/// `Option<&[u8]>` for the nullable `Option<T>`, `Option<String>` and
/// `Option<Vec<u8>>`. Each writes its value borrowed where the column's
/// encoding allows.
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

/// Borrowed bytes for a `Vec<u8>` field.
impl<'a, E> FieldIs<&'a [u8]> for Column<E, Vec<u8>, Scalar> {
    fn write<'v>(&self, value: &'v &'a [u8]) -> ValueRef<'v> {
        ValueRef::Bytes(value)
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

/// Borrowed bytes, or none, for an `Option<Vec<u8>>` field.
impl<'a, E> FieldIs<Option<&'a [u8]>> for Column<E, Option<Vec<u8>>, Scalar> {
    fn write<'v>(&self, value: &'v Option<&'a [u8]>) -> ValueRef<'v> {
        match value {
            Some(value) => ValueRef::Bytes(value),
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

/// Bytes borrowed or owned, for a `Vec<u8>` field.
impl<'a, E> FieldIs<Cow<'a, [u8]>> for Column<E, Vec<u8>, Scalar> {
    fn write<'v>(&self, value: &'v Cow<'a, [u8]>) -> ValueRef<'v> {
        ValueRef::Bytes(value)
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
            return columns[i].sql_type as u8 == column.sql_type as u8;
        }

        i += 1;
    }

    false
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }

    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }

        i += 1;
    }

    true
}

/// For an `Insertable` companion: the error message of the first field
/// the entity requires on insert that `provided` lacks. `required` pairs
/// a field with its message. The generated code panics with it in its
/// own `const` item, so the error points at the user's derive rather
/// than into this function (or into `core`'s panic machinery, whose
/// source may not be installed).
pub const fn missing_insert_field(
    required: &'static [(&'static str, &'static str)],
    provided: &[&str],
) -> Option<&'static str> {
    let mut i = 0;
    while i < required.len() {
        let (field, message) = required[i];
        let mut found = false;
        let mut j = 0;
        while j < provided.len() {
            if str_eq(field, provided[j]) {
                found = true;
            }

            j += 1;
        }

        if !found {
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

/// Bytes borrowed from a `Vec<u8>` field.
impl<'a> Lend<'a, Vec<u8>> for &'a [u8] {
    fn lend(field: &'a Vec<u8>) -> Self {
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

/// Nullable bytes borrowed from an `Option<Vec<u8>>` field.
impl<'a> Lend<'a, Option<Vec<u8>>> for Option<&'a [u8]> {
    fn lend(field: &'a Option<Vec<u8>>) -> Self {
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

/// Bytes borrowed from a `Vec<u8>` field into a `Cow`.
impl<'a> Lend<'a, Vec<u8>> for Cow<'a, [u8]> {
    fn lend(field: &'a Vec<u8>) -> Self {
        Cow::Borrowed(field)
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
