//! Rust types for a database schema (feature `schema`): one entity per
//! table, and one enum or struct per enum and composite type, written into
//! `OUT_DIR` for `rupa::include_schema!`.

mod capabilities;
mod casing;
mod catalog;
mod composites;
mod database;
mod declared;
mod derives;
mod docs;
mod enums;
mod error;
mod fields;
mod history;
mod kept;
mod keys;
mod model;
mod names;
mod options;
mod overrides;
mod planned;
mod render;
mod render_types;
mod resolve;
mod retype;
mod rust_type;
mod said;
mod source;
mod steps;
mod text;
mod type_docs;
mod type_options;
mod types;
mod warning;

pub use capabilities::Capabilities;
pub use catalog::CatalogMigrations;
pub use database::DatabaseMigrations;
pub use error::{Expected, Named, OptionScope, SchemaError, UnknownPart};
pub(crate) use history::{Body as MigrationBody, Migration, Places};
pub use options::{ColumnOptions, SchemaOptions, TableOptions};
pub use planned::Planned;
pub use type_options::{CompositeOptions, EnumOptions};

pub(crate) use source::{compile, from_history};
pub(crate) use steps::{Lowered, Unknown, lower};
pub(crate) use warning::Warning;
#[cfg(test)]
mod tests;
