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
//! equalities a condition requires and the columns it reads), so that it
//! can run at compile time; a query built at run time reads its IR into
//! those shapes ([`fixed_by`]).

mod fixed;
mod ir;
mod shape;
#[cfg(test)]
mod tests;

pub(super) use ir::{fixed_by, source_column};
pub(super) use shape::same;
