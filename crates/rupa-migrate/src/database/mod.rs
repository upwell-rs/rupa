//! The schema of a database as plain data: its types, its tables with their
//! columns, keys and indexes, and what else it holds by name. Unlike
//! [`Table`](crate::schema::Table), which a plan creates, everything here is
//! owned text a database reported.
//!
//! With the `schema` feature, each mode's `read_schema` reads it from a
//! database a migration session is connected to.

mod object;
#[cfg(all(feature = "schema", any(feature = "sync", feature = "async")))]
pub(crate) mod read;
mod schema;
pub(crate) mod sqlite;
mod table;
#[cfg(feature = "schema")]
pub(crate) mod types;
mod uniques;

pub use object::{DatabaseObject, ObjectKind};
pub use schema::{DatabaseSchema, DatabaseType, DatabaseTypeKind};
pub use table::{
    DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, DatabaseTable, DatabaseUnique, Supplied,
};
pub(crate) use uniques::separate_uniques;
