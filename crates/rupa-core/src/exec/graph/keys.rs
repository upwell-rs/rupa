//! The values that rows of a graph pass on to each other.

use crate::value::Value;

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
