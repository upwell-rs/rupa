//! Entities generated from a database that migrations set up, used against
//! real databases by this crate's tests.

#![allow(missing_docs, reason = "generated from the database")]

/// The tables of the `primary` stream's SQLite database, as the build script
/// generated them.
pub mod schema {
    rupa::include_schema!("primary");
}
