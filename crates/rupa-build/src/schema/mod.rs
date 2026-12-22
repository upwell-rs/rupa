//! Rust types for a database schema (feature `schema`): one entity per
//! table, and one enum or struct per enum and composite type, written into
//! `OUT_DIR` for `rupa::include_schema!`.

mod capabilities;
mod casing;
mod composites;
mod database;
mod derives;
mod docs;
mod enums;
mod error;
mod kept;
mod keys;
mod model;
mod names;
mod options;
mod overrides;
mod render;
mod render_types;
mod resolve;
mod rust_type;
mod text;
mod type_docs;
mod type_options;
mod types;

pub use capabilities::Capabilities;
pub use database::DatabaseMigrations;
pub use error::{Expected, Named, OptionScope, SchemaError};
pub use options::{ColumnOptions, SchemaOptions, TableOptions};
pub use type_options::{CompositeOptions, EnumOptions};

use rupa_migrate::DatabaseSchema;

/// Subdirectory of `OUT_DIR` that `include_schema!` reads generated types from.
const GENERATED_DIR: &str = "rupa-schema";

/// The source of the types for `schema`.
fn generate(schema: &DatabaseSchema, options: &SchemaOptions) -> Result<String, SchemaError> {
    let labels = resolve::labels(schema, options)?;
    let kept = kept::Kept::new(schema, options, &labels)?;
    let types = types::build(schema, options, &kept)?;
    let mut items = resolve::items(schema, options, &labels, &types)?;

    types.check_names(&items)?;
    keys::resolve(&mut items);

    Ok(render::source(&types, &items))
}

#[cfg(test)]
mod tests;
