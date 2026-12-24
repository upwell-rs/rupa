//! Build-script helpers that turn RUPA project layouts into generated code.
//!
//! Generation writes only into `OUT_DIR`; the matching runtime crate includes
//! the result (for migrations, `rupa::migrate::include_migrations!`). With
//! the `schema` feature, `Migrations::from_database` also generates the
//! Rust types of a migrated database, for `rupa::include_schema!`.

#![warn(missing_docs)]

#[cfg(test)]
mod golden;
mod migrations;
mod out;
#[cfg(feature = "schema")]
mod schema;

pub use migrations::{DEFAULT_DIR, Error, Migrations, Violation};
#[cfg(feature = "schema")]
pub use rupa_migrate::Engine;
pub use rupa_migrate::VersionScheme;
#[cfg(feature = "schema")]
pub use schema::{
    Capabilities, ColumnOptions, CompositeOptions, DatabaseMigrations, EnumOptions, Expected,
    Named, OptionScope, SchemaError, SchemaOptions, TableOptions,
};
