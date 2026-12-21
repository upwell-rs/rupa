//! The schema of a database as plain data: its types and its tables with
//! their columns, keys and indexes. Unlike [`Table`](crate::schema::Table),
//! which a plan creates, everything here is owned text a database reported.

mod schema;
mod table;

pub use schema::{DatabaseSchema, DatabaseType, DatabaseTypeKind};
pub use table::{
    DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, DatabaseTable, DatabaseUnique, Supplied,
};
