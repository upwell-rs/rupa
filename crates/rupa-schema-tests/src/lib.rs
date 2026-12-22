//! Entities generated from a database that migrations set up, used against
//! real databases by this crate's tests.

#![allow(missing_docs, reason = "generated from the database")]

/// The tables of the `primary` and `tags` streams' SQLite databases, as the
/// build script generated them, both included into this one module.
pub mod schema {
    rupa::include_schema!("primary");
    rupa::include_schema!("tags");
}
