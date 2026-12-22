//! Folding plans into the schema they leave behind: [`Folder`], and the
//! check that every migration of a catalog can follow the ones before it.

mod catalog;
mod columns;
mod doubt;
mod enums;
mod error;
mod finish;
mod folder;
mod generated;
mod graves;
mod indexes;
mod keys;
mod names;
mod parts;
mod spell;
mod state;
mod step;
mod strays;
mod tables;
mod types;

#[cfg(test)]
mod tests;

pub use error::{FoldError, FoldErrorKind, PlanSource, SchemaObject};
pub use folder::Folder;

use graves::Graves;

pub(crate) use state::{Context, Mode, Unknown};
