//! The catalog of a directory of migrations: discovery, the checks at build
//! time and the generated source.

mod builder;
mod discover;
mod error;
mod frontmatter;
mod header;
mod isolation;
mod kind;
mod render;
#[cfg(feature = "schema")]
mod types;

pub use builder::{DEFAULT_DIR, Migrations};
pub use error::{Error, Violation};

#[cfg(test)]
mod tests;
