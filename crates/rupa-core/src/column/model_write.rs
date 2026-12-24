//! What `#[derive(Model)]` writes for a model with `insert` or `update`:
//! which of its fields a statement writes, decided in constants from the
//! base's [`ColumnMeta`], and the values of those fields.
//!
//! The derive sees the model's fields but not which columns of the base are
//! generated or keys, so it emits a value for each field and these functions
//! leave out the ones the statement does not write.

use super::{Column, ColumnMeta};
use crate::custom::str_eq;
use crate::key::{KeyError, KeyWriter};
use crate::value::{ScalarColumn, ValueRef};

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

/// A model's `#[id]` field, for the entity's key field of type `T`: a `T`,
/// or an `Option<T>` whose `None` is a row that is not stored yet.
#[diagnostic::on_unimplemented(
    message = "a key field of type `{Self}` does not match the entity's key field",
    label = "expected `{T}` or `Option<{T}>`"
)]
pub trait KeyField<T> {
    /// The key, unless the row is not stored yet.
    fn key(&self) -> Option<&T>;
}

impl<T: ScalarColumn> KeyField<T> for T {
    fn key(&self) -> Option<&T> {
        Some(self)
    }
}

impl<T: ScalarColumn> KeyField<T> for Option<T> {
    fn key(&self) -> Option<&T> {
        self.as_ref()
    }
}

/// `value`, a model's `#[id]` field, as an insert writes it to `column`: a
/// key that is `None` is `NULL`.
pub fn key_value<'v, F: KeyField<T>, E, T, K>(
    column: &Column<E, T, K>,
    value: &'v F,
) -> ValueRef<'v>
where
    T: 'v,
{
    match value.key() {
        Some(key) => column.encode_ref(key),
        None => ValueRef::Null(column.sql_type()),
    }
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
