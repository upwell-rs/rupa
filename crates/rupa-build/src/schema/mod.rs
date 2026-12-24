//! Rust types for a database schema (feature `schema`): one entity per
//! table, written into `OUT_DIR` for `rupa::include_schema!`.

mod capabilities;
mod database;
mod docs;
mod error;
mod keys;
mod model;
mod names;
mod options;
mod render;
mod resolve;
mod rust_type;
mod text;

pub use capabilities::Capabilities;
pub use database::DatabaseMigrations;
pub use error::{Expected, Named, OptionScope, SchemaError};
pub use options::{ColumnOptions, SchemaOptions, TableOptions};

use rupa_migrate::DatabaseSchema;

/// Subdirectory of `OUT_DIR` that `include_schema!` reads generated types from.
const GENERATED_DIR: &str = "rupa-schema";

/// The source of the types for `schema`.
fn generate(schema: &DatabaseSchema, options: &SchemaOptions) -> Result<String, SchemaError> {
    let mut items = resolve::items(schema, options)?;

    keys::resolve(&mut items);

    Ok(render::source(&items))
}

#[cfg(test)]
mod tests;
