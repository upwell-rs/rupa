//! The catalog of a stream's migrations: its entries, their checksums, and
//! what each engine can run of them.

mod checksum;
mod encode;
mod entry;
mod error;
mod identity;
mod render;

pub use entry::{CHECKSUM_FORMAT, Catalog, CatalogEntry, Checksum, Covered};
pub use error::ValidationError;
pub use identity::LoweringPanicked;

#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use render::native;
pub(crate) use render::{normalize, render, render_step};

#[cfg(test)]
mod tests;
