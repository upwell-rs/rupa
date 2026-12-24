//! The values that rows of a graph pass on to each other, and the key a
//! graph gives back.

use crate::entity::IdValues;
use crate::error::ResultError;
use crate::value::{ScalarColumn, Value};

#[cfg(test)]
mod tests;

/// A row of a [`Graph`](super::Graph).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub(super) usize);

/// A value a statement of a graph binds.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Input {
    /// A value known before the graph runs.
    Value(Value),
    /// A column of an earlier row, known once that row is written:
    /// [`Graph::column`](super::Graph::column) makes it.
    Stored(StoredColumn),
}

/// The place of a column read back from a row of a graph: the row, and the
/// column's position among those read back from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredColumn {
    pub(super) node: NodeId,
    pub(super) at: usize,
}

/// A column of a row whose value comes from another row of the graph: a
/// child's foreign key from its parent, or a row's from the row joined to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The column that holds the value.
    pub column: &'static str,
    /// The value.
    pub value: Input,
}

/// An id read back from the database: a scalar, or a tuple of them for a
/// composite id. Every id type an entity can have is one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an id that can be read back",
    note = "an id is a scalar, or a tuple of up to four"
)]
pub trait StoredKey: IdValues {
    /// The id of these column values, in `Relation::ID_COLUMNS` order.
    ///
    /// # Errors
    ///
    /// When there is another number of values, or one is not of its type.
    fn from_key(values: Vec<Value>) -> Result<Self, ResultError>;
}

impl<T: ScalarColumn> StoredKey for T {
    fn from_key(values: Vec<Value>) -> Result<Self, ResultError> {
        let [value] = parts(values)?;

        Ok(T::from_value(value)?)
    }
}

/// Composite ids: one scalar per id column, in field order.
macro_rules! tuple_keys {
    ($(($($part:ident $value:ident),+)),+ $(,)?) => {$(
        impl<$($part: ScalarColumn),+> StoredKey for ($($part,)+) {
            fn from_key(values: Vec<Value>) -> Result<Self, ResultError> {
                let [$($value),+] = parts(values)?;

                Ok(($($part::from_value($value)?,)+))
            }
        }
    )+};
}

tuple_keys!((A a, B b), (A a, B b, C c), (A a, B b, C c, D d));

/// The `N` values of a key.
fn parts<const N: usize>(values: Vec<Value>) -> Result<[Value; N], ResultError> {
    values.try_into().map_err(|_| ResultError::ShapeMismatch)
}
