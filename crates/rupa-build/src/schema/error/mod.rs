//! Why a schema can't be turned into Rust types.

mod kinds;
mod schema;

pub use kinds::{Expected, Named, OptionScope};
pub use schema::SchemaError;
