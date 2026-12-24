//! Composite values on sqlx, in PostgreSQL's binary record format.
//!
//! Writing: the server checks each field's type exactly, and sqlx encodes a
//! parameter before it knows its type. So the fields of a composite type are
//! read from the catalog once per connection, checked against the Rust
//! type's by name and order, and each field is written as the database's
//! type, an integer narrowed to its width.
//!
//! Reading: sqlx describes a column of a composite type with its fields'
//! names and types. The record is decoded by those types, with sqlx's own
//! record decoder (the one its derived composite types use), then checked
//! against the Rust type's fields and converted to their types.

mod oid;
mod read;
mod resolve;
mod write;

pub use read::{ConvertError, FieldReadError};
pub(super) use read::{Decoded, convert, field_value};
pub(super) use resolve::resolve;
pub use write::WriteError;
pub(super) use write::{Record, write_field};
