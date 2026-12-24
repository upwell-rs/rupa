//! Why a schema can't be turned into Rust types.

mod kinds;
mod schema;
mod step;

pub use kinds::{Expected, Named, OptionScope, UnknownPart};
pub use schema::SchemaError;
