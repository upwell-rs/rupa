//! Types a database or an application declares itself: what a column of one
//! stores, the PostgreSQL type's name, and the values an enum column holds.
//!
//! An enum column is a Rust enum that implements [`EnumValue`], usually
//! through `#[derive(EnumValue)]`. Its values travel as an [`EnumLabel`],
//! which points at the label in the [`CustomType`] and copies no text.

mod enums;
mod label;
mod ty;

pub use enums::{EnumValue, UnknownLabel};
pub use label::EnumLabel;
pub use ty::{CustomKind, CustomType, TypeName};

pub(crate) use ty::str_eq;

#[cfg(test)]
mod tests;
