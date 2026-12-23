//! `#[derive(EnumValue)]`: an enum without data as a column of labels.
//!
//! ```text
//! #[derive(EnumValue)]
//! #[enum_value(schema = "sales", name = "order_status", rename_all = "kebab-case")]
//! enum OrderStatus {
//!     New,
//!     InProgress,                          // in-progress
//!     #[enum_value(rename = "on hold")]
//!     Paused,
//! }
//! ```
//!
//! It implements `EnumValue`, `ScalarColumn` and `Comparable`. A label is the
//! variant's name as written, in the casing `rename_all` names, or what
//! `rename` says. Two variants with one label don't compile.

mod bits;
mod casing;
mod expand;
pub(crate) mod parse;

#[cfg(test)]
mod tests;

pub use expand::derive;
