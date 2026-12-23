//! Build-script helpers that turn RUPA project layouts into generated code.
//!
//! Generation writes only into `OUT_DIR`; the matching runtime crate includes
//! the result (for migrations, `rupa::migrate::include_migrations!`). With
//! the `schema` feature, the Rust types of the tables are generated too, for
//! `rupa::include_schema!`: from the migrations themselves
//! (`Migrations::schema`, `Migrations::from_catalog`) or from a migrated
//! database (`Migrations::from_database`).

#![warn(missing_docs)]

#[cfg(test)]
mod golden;
mod migrations;
mod out;
mod position;
#[cfg(feature = "schema")]
mod schema;
#[cfg(test)]
mod testing;

pub use migrations::{DEFAULT_DIR, Error, Migrations, Violation};
pub use position::SourcePosition;
#[cfg(feature = "schema")]
pub use rupa_migrate::Engine;
pub use rupa_migrate::VersionScheme;
#[cfg(feature = "schema")]
pub use schema::{
    Capabilities, CatalogMigrations, ColumnOptions, CompositeOptions, DatabaseMigrations,
    EnumOptions, Expected, Named, OptionScope, Planned, SchemaError, SchemaOptions, TableOptions,
    UnknownPart,
};
