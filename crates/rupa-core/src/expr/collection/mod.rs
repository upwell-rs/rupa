//! Filters on columns that hold several values: arrays (`Vec<T>`,
//! PostgreSQL's only) and sets of an enum's labels (`EnumSet<E>`, on every
//! engine).
//!
//! Each filter is a DSL call, lowered per dialect when the statement is
//! rendered: PostgreSQL's array operators for an array, and a bitwise `&`
//! over the set's bits for a set, which every engine has.

mod array;
mod filters;
mod lowering;
#[cfg(feature = "enumset")]
mod set;

pub(crate) use array::{ARRAY_CONTAINS_ALL, ARRAY_OVERLAPS};
pub use filters::{ArrayColumn, Collection, CollectionOps};
#[cfg(feature = "enumset")]
pub(crate) use set::{SET_CONTAINS_ALL, SET_OVERLAPS};
