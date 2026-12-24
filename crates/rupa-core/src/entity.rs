use crate::column::{ColumnMeta, Reference};
use crate::error::ResultError;
use crate::ir::TableRef;
use crate::key::IdArg;
use crate::model::BatchLoads;
use crate::row::Row;
use crate::value::{ScalarColumn, Value};

#[cfg(test)]
mod tests;

/// Decodes one row, by position, into `Self`.
pub trait FromRow: Sized {
    /// Decodes `row`, whose columns are in projection order.
    fn from_row(row: &dyn Row) -> Result<Self, ResultError>;

    /// How a streamed batch of these rows loads its `#[loaded]` fields:
    /// `#[derive(Model)]` answers it for a model that has some. Generated
    /// code's; not public API.
    #[doc(hidden)]
    fn batch_loads() -> Option<BatchLoads<Self>> {
        None
    }
}

/// An entity id type: a scalar for one id column, a tuple of scalars (up to
/// 4) for several. It is a key of itself ([`IdArg<Self>`]), whose values
/// are written in `Relation::ID_COLUMNS` order and borrowed from the id.
/// Lookups take any [`IdArg`] of the id, so callers can pass borrowed keys.
/// Such an id can also be read back from the database.
pub trait IdValues: IdArg<Self> + Sized {
    /// The id of these column values, in `Relation::ID_COLUMNS` order.
    ///
    /// # Errors
    ///
    /// When there is another number of values, or one is not of its type.
    fn from_key(values: Vec<Value>) -> Result<Self, ResultError>;
}

impl<T: ScalarColumn> IdValues for T {
    fn from_key(values: Vec<Value>) -> Result<Self, ResultError> {
        let [value] = parts(values)?;

        Ok(T::from_value(value)?)
    }
}

/// Composite ids: one scalar per id column, in field order.
macro_rules! tuple_ids {
    ($(($($part:ident $value:ident),+)),+ $(,)?) => {$(
        impl<$($part: ScalarColumn),+> IdValues for ($($part,)+) {
            fn from_key(values: Vec<Value>) -> Result<Self, ResultError> {
                let [$($value),+] = parts(values)?;

                Ok(($($part::from_value($value)?,)+))
            }
        }
    )+};
}

tuple_ids!((A a, B b), (A a, B b, C c), (A a, B b, C c, D d));

/// The `N` values of a key.
fn parts<const N: usize>(values: Vec<Value>) -> Result<[Value; N], ResultError> {
    values.try_into().map_err(|_| ResultError::ShapeMismatch)
}

/// A table and its columns: everything a schema, a column handle or a
/// write statement needs, with no row type. `#[derive(Entity)]` and
/// `rupa::table!` both implement it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a relation",
    note = "derive `Entity` for it, or declare it with `rupa::table!`"
)]
pub trait Relation: 'static {
    /// The table, with its schema if any.
    const TABLE: TableRef;
    /// Id column names. A slice so that composite ids need no trait change.
    const ID_COLUMNS: &'static [&'static str];
    /// All columns, in the order used for projection and `Entity::to_values`.
    const COLUMNS: &'static [ColumnMeta];
    /// Every unique key of the table besides its primary key, when the
    /// relation declares them (`#[entity(unique_keys(..))]`); `None` when it
    /// does not. A declaration promises that the table has no other unique
    /// constraint or index: MySQL upserts rely on it, since MySQL cannot
    /// name the key a conflict is detected on, and the memory backend
    /// enforces the declared keys.
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> = None;
    /// Foreign keys of several columns, which reference a composite key
    /// (`#[entity(foreign_key(..))]`). A single-column foreign key is on its
    /// column instead ([`ColumnMeta::references`]).
    const KEY_REFERENCES: &'static [KeyReference] = &[];
}

/// A foreign key of several columns of a relation, referencing a composite
/// key: `FOREIGN KEY (a, b) REFERENCES t (x, y)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyReference {
    /// The referencing columns, paired in order with the referenced ones.
    pub columns: &'static [&'static str],
    /// The referenced table and its key columns.
    pub references: Reference,
}

/// A unique key of a relation other than its primary key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UniqueKey {
    /// The constraint's name, which an upsert can name as its target.
    pub name: Option<&'static str>,
    /// The key's columns.
    pub columns: &'static [&'static str],
}

impl UniqueKey {
    /// An unnamed key over `columns`.
    pub const fn new(columns: &'static [&'static str]) -> Self {
        Self {
            name: None,
            columns,
        }
    }

    /// A key over `columns`, the constraint named `name`.
    pub const fn named(name: &'static str, columns: &'static [&'static str]) -> Self {
        Self {
            name: Some(name),
            columns,
        }
    }
}

/// A table-backed type with rows to read. Implementing `Entity` grants no
/// read-by-id, insert, update or delete surface; those are the separate
/// [entity capabilities](crate::capability).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an entity",
    note = "derive or implement `Entity` for it; a `rupa::table!` relation is one when declared `as Row`"
)]
pub trait Entity: Relation + FromRow {
    /// The id type: a scalar for single-column ids, a tuple of scalars for
    /// composite ones. An entity names at least one key column in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS): a table without a key is a
    /// [`Relation`] only.
    type Id: IdValues;

    /// This entity's id, borrowed: `&Id` for a single id column, a tuple of
    /// borrowed parts (`(&A, &B)`) for a composite id, in field order. It is
    /// a [key](crate::key) of the id, so `get::<E>(&entity.id())` finds the
    /// row again without copying the id.
    ///
    /// It must write one value per id column, and never refuse itself: a
    /// delete of the entity's own row
    /// ([`DeleteBuilder::one`](crate::builder::DeleteBuilder::one)) relies
    /// on both, and refuses the query when either breaks.
    type IdRef<'a>: IdArg<Self::Id>
    where
        Self: 'a;

    /// This entity's id, borrowed.
    fn id(&self) -> Self::IdRef<'_>;

    /// Field values in `COLUMNS` order.
    fn to_values(&self) -> Vec<Value>;
}
