//! What a cursor's sort keys fix of a joined row, through functional
//! dependence: a source whose unique key the keys hold is fixed, and so is
//! one whose unique key a join condition equates with fixed values, such as
//! the parent an `INNER JOIN` reaches along a child's foreign key.
//!
//! "Fixed" is about two rows of the query whose sort keys are equal: they
//! hold the same row of a fixed source (or both hold its `NULL`s, where a
//! left join found none), and the same value in a fixed column.
//!
//! The analysis is `const` code over the shapes of the joins (the
//! equalities a condition requires and the columns it reads): `#[query]`
//! runs it at compile time on the joins it declares ([`cursor_unique`]),
//! and a query built at run time reads its IR into those shapes
//! ([`fixed_by`]).

mod check;
mod declared;
mod fixed;
mod ir;
mod shape;
#[cfg(test)]
mod tests;

pub use check::{RowKind, cursor_unique, fixed_width};
pub use declared::{GroupField, GroupKey, RelationEdge, RelationKey};
pub use fixed::FixedColumn;
pub(super) use ir::{fixed_by, source_column};
pub(super) use shape::same;
pub use shape::{JoinShape, Side, SourceColumn};
