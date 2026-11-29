use crate::column::ColumnMeta;
use crate::error::ResultError;
use crate::ir::TableRef;
use crate::row::Row;
use crate::value::{ScalarColumn, Value};

/// Decodes one row, by position, into `Self`.
pub trait FromRow: Sized {
    /// Decodes `row`, whose columns are in projection order.
    fn from_row(row: &dyn Row) -> Result<Self, ResultError>;
}

/// An entity id, as the values of its id columns (in `Relation::ID_COLUMNS` order).
/// Only single scalar ids are implemented; composite ids would add tuple impls.
pub trait IdValues {
    /// The id column values, in `Relation::ID_COLUMNS` order.
    fn id_values(&self) -> Vec<Value>;
}

impl<T: ScalarColumn> IdValues for T {
    fn id_values(&self) -> Vec<Value> {
        vec![self.to_value()]
    }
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
/// insert, update or delete surface; those are separate capability traits.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an entity",
    note = "derive or implement `Entity` for it; a `rupa::table!` relation is one when declared `as Row`"
)]
pub trait Entity: Relation + FromRow {
    /// The id type: a scalar for single-column ids.
    type Id: IdValues;

    /// This entity's id.
    fn id(&self) -> &Self::Id;

    /// Field values in `COLUMNS` order.
    fn to_values(&self) -> Vec<Value>;
}
