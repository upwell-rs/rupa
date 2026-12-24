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
//!
//! An array column is a `Vec` of an [`ArrayElement`], and its values travel
//! as an [`ArrayValue`].
//!
//! A set column, with the feature `enumset`, is an `enumset::EnumSet` of an
//! enum that derives both `EnumValue` and `EnumSetType`. Its values travel
//! as a [`LabelSet`].

mod array;
mod bits;
mod composite;
#[cfg(feature = "enumset")]
mod enum_set;
mod enums;
mod label;
mod name;
mod set;
mod ty;

pub use array::{ArrayElement, ArrayValue};
#[doc(hidden)]
pub use bits::compact_bits;
pub use composite::{Composite, CompositeFields, CompositeValue, FieldMismatch};
pub use enums::{EnumValue, UnknownLabel};
#[doc(hidden)]
pub use enums::{has_labels, has_labels_in_order};
pub use label::EnumLabel;
pub use name::TypeName;
pub use set::{LabelBits, LabelSet, SetBits, UnknownBit};
pub use ty::{CompositeField, CustomKind, CustomType};

pub(crate) use name::str_eq;

#[cfg(test)]
mod tests;
