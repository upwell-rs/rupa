//! Types a database or an application declares itself: what a column of one
//! stores, the PostgreSQL type's name, and the values an enum or a composite
//! column holds.
//!
//! An enum column is a Rust enum that implements [`EnumValue`], usually
//! through `#[derive(EnumValue)]`. Its values travel as an [`EnumLabel`],
//! which points at the label in the [`CustomType`] and copies no text.
//!
//! A composite column is a Rust struct that implements [`Composite`],
//! usually through `#[derive(Composite)]`. Its values travel as a
//! [`CompositeValue`], one [`Value`](crate::Value) per field.

mod composite;
mod enums;
mod label;
mod ty;

pub use composite::{Composite, CompositeFields, CompositeValue, FieldMismatch};
pub use enums::{EnumValue, UnknownLabel};
pub use label::EnumLabel;
pub use ty::{CompositeField, CustomKind, CustomType, TypeName};

pub(crate) use ty::str_eq;

#[cfg(test)]
mod tests;
