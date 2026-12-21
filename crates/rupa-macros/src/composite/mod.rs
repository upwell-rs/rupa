//! `#[derive(Composite)]`: a struct as a PostgreSQL composite column.
//!
//! ```text
//! #[derive(Composite)]
//! #[composite(schema = "sales", name = "address")]
//! struct Address {
//!     street: Option<String>,
//!     #[composite(rename = "zip code")]
//!     zip: Option<String>,
//! }
//! ```
//!
//! It implements `Composite`, `ScalarColumn`, `Comparable` and `FromRow`.
//! A field's name in the database is its Rust name, or what `rename` says;
//! every field is an `Option`, and two fields with one name don't compile.

mod expand;
mod parse;

#[cfg(test)]
mod tests;

pub use expand::derive;
