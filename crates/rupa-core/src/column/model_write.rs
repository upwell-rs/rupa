//! What `#[derive(Model)]` writes for a model with `insert` or `update`:
//! which of its fields a statement writes, decided in constants from the
//! base's [`ColumnMeta`], and the values of those fields.
//!
//! The derive sees the model's fields but not which columns of the base are
//! generated or keys, so it emits a value for each field and these functions
//! leave out the ones the statement does not write.

use std::iter;

use super::{Column, ColumnMeta};
use crate::custom::str_eq;
use crate::key::{KeyError, KeyWriter};
use crate::value::{ScalarColumn, ValueRef};

#[cfg(test)]
mod tests;

/// The statement a model's fields are written by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WriteKind {
    /// An insert, which leaves out generated columns.
    Insert,
    /// An update, which leaves out generated columns and the key.
    Update,
}

/// The column of the entity field `field`, if `columns` has it.
const fn column_of<'c>(columns: &'c [ColumnMeta], field: &str) -> Option<&'c ColumnMeta> {
    let mut i = 0;

    while i < columns.len() {
        if str_eq(columns[i].field, field) {
            return Some(&columns[i]);
        }

        i += 1;
    }

    None
}

/// Whether `field` is one of the entity fields `fields`.
pub const fn holds_field(fields: &[&str], field: &str) -> bool {
    let mut i = 0;

    while i < fields.len() {
        if str_eq(fields[i], field) {
            return true;
        }

        i += 1;
    }

    false
}

/// Whether the key of a row that one of `links` joins supplies the column of
/// the entity field `field`. Each link pairs the joined row's columns with
/// those of `columns` that refer to them.
pub const fn is_supplied(links: &[&[(&str, &str)]], columns: &[ColumnMeta], field: &str) -> bool {
    let Some(column) = column_of(columns, field) else {
        return false;
    };
    let mut i = 0;

    while i < links.len() {
        if refers_with(links[i], column.name) {
            return true;
        }

        i += 1;
    }

    false
}

/// Whether `column` is one of the referring columns of `link`, the second of
/// each pair.
pub(crate) const fn refers_with(link: &[(&str, &str)], column: &str) -> bool {
    let mut i = 0;

    while i < link.len() {
        if str_eq(link[i].1, column) {
            return true;
        }

        i += 1;
    }

    false
}

/// Whether the database generates the column of the entity field `field`. One
/// that `columns` lacks counts as generated: the derived code names its
/// handle, which is the error to report.
pub const fn is_generated(columns: &[ColumnMeta], field: &str) -> bool {
    match column_of(columns, field) {
        Some(column) => column.generated.is_some(),
        None => true,
    }
}

/// For each of `fields`, entity fields a model holds, whether `kind` writes
/// its column. One that `columns` lacks counts as written, so it is never
/// left out silently; the derived code names its handle, which then does not
/// compile.
pub const fn written_fields<const N: usize>(
    columns: &[ColumnMeta],
    fields: &[&str; N],
    kind: WriteKind,
) -> [bool; N] {
    let mut written = [true; N];
    let mut i = 0;

    while i < N {
        if let Some(column) = column_of(columns, fields[i]) {
            written[i] = column.generated.is_none()
                && match kind {
                    WriteKind::Insert => true,
                    WriteKind::Update => !column.primary_key,
                };
        }

        i += 1;
    }

    written
}

/// How many fields [`written_fields`] found.
pub const fn count_written(written: &[bool]) -> usize {
    let (mut i, mut count) = (0, 0);

    while i < written.len() {
        if written[i] {
            count += 1;
        }

        i += 1;
    }

    count
}

/// The column names of the `W` fields among `fields` that are `written`, in
/// order.
pub const fn written_columns<const N: usize, const W: usize>(
    columns: &[ColumnMeta],
    fields: &[&'static str; N],
    written: &[bool; N],
) -> [&'static str; W] {
    let mut names = [""; W];
    let (mut i, mut next) = (0, 0);

    while i < N {
        if written[i] {
            names[next] = match column_of(columns, fields[i]) {
                Some(column) => column.name,
                None => fields[i],
            };
            next += 1;
        }

        i += 1;
    }

    names
}

/// The values of the `W` written fields, in order; `None` is a field the
/// statement does not write. A row's length is known, so what collects it
/// allocates once.
pub fn written_values<const N: usize, const W: usize>(
    values: [Option<ValueRef<'_>>; N],
) -> impl ExactSizeIterator<Item = ValueRef<'_>> {
    let mut values = values.into_iter().flatten();

    std::array::from_fn::<_, W, _>(|_| values.next().expect("a value per written field"))
        .into_iter()
}

/// Each of `columns` with its value of `values`, in order.
///
/// # Panics
///
/// If there is not exactly one value per column. Pairing them up to the
/// shorter one would lose a value without a trace.
pub fn with_values<V>(
    columns: impl IntoIterator<Item = &'static str>,
    values: impl IntoIterator<Item = V>,
) -> impl Iterator<Item = (&'static str, V)> {
    let mut columns = columns.into_iter();
    let mut values = values.into_iter();

    iter::from_fn(move || match (columns.next(), values.next()) {
        (Some(column), Some(value)) => Some((column, value)),
        (None, None) => None,
        (Some(column), None) => panic!("expected a value for the column `{column}` to write"),
        (None, Some(_)) => panic!("expected no more values to write than columns"),
    })
}

/// A model's `#[id]` field, for the entity's key field of type `T`: a `T`,
/// or an `Option<T>` whose `None` is a row that is not stored yet.
#[diagnostic::on_unimplemented(
    message = "a key field of type `{Self}` does not match the entity's key field",
    label = "expected `{T}` or `Option<{T}>`"
)]
pub trait KeyField<T> {
    /// Whether the field is an `Option`, which can say that the row is not
    /// stored yet.
    const OPTIONAL: bool;

    /// The key, unless the row is not stored yet.
    fn key(&self) -> Option<&T>;
}

impl<T: ScalarColumn> KeyField<T> for T {
    const OPTIONAL: bool = false;

    fn key(&self) -> Option<&T> {
        Some(self)
    }
}

impl<T: ScalarColumn> KeyField<T> for Option<T> {
    const OPTIONAL: bool = true;

    fn key(&self) -> Option<&T> {
        self.as_ref()
    }
}

/// Whether a model's `#[id]` field of type `F`, for `column`'s key field, is
/// an `Option`.
pub const fn optional_key<F: KeyField<T>, E, T, K>(_column: &Column<E, T, K>) -> bool {
    F::OPTIONAL
}

/// Compile-time check that a model's `#[id]` field of type `F` can be
/// inserted as the entity's key field `Self` handles, where `GENERATED` is
/// whether the database generates the column. Only then may the field be an
/// `Option`: a `None` for any other key would be stored as `NULL`, which
/// SQLite admits and no read can decode.
#[diagnostic::on_unimplemented(
    message = "a model with `insert` can't have a key field of type `{F}` here",
    label = "expected the type of the entity's key field",
    note = "the entity's key field is `{Self}`",
    note = "an inserted key is an `Option` only where the entity marks it generated: the application supplies any other key, and its `None` would be stored as NULL"
)]
pub trait InsertsKey<F, const GENERATED: bool> {
    /// `value`, encoded as the entity field stores it, borrowed from it
    /// where the encoding allows.
    fn write<'v>(&self, value: &'v F) -> ValueRef<'v>;
}

impl<E, T, K, const GENERATED: bool> InsertsKey<T, GENERATED> for Column<E, T, K> {
    fn write<'v>(&self, value: &'v T) -> ValueRef<'v> {
        self.encode_ref(value)
    }
}

/// A generated key, `None` for a row that is not stored yet. An insert leaves
/// its column out, so the value is never sent.
impl<E, T, K> InsertsKey<Option<T>, true> for Column<E, T, K> {
    fn write<'v>(&self, value: &'v Option<T>) -> ValueRef<'v> {
        match value {
            Some(key) => self.encode_ref(key),
            None => ValueRef::Null(self.sql_type()),
        }
    }
}

/// `value`, a model's `#[id]` field, as an insert writes it to `column`.
pub fn insert_key<'v, F, const GENERATED: bool, C: InsertsKey<F, GENERATED>>(
    column: &C,
    value: &'v F,
) -> ValueRef<'v> {
    column.write(value)
}

/// Writes `value`, a model's `#[id]` field, as the key part of `column`'s
/// key field.
///
/// # Errors
///
/// [`KeyError::Missing`] for a key that is `None`: the row it would name is
/// not stored yet.
pub fn write_key_field<'k, F: KeyField<T>, E, T: ScalarColumn, K>(
    _column: &Column<E, T, K>,
    value: &'k F,
    key: &mut KeyWriter<'k>,
) -> Result<(), KeyError> {
    key.scalar(value.key().ok_or(KeyError::Missing)?);

    Ok(())
}
