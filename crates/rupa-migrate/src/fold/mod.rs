//! Folding plans into the schema they leave behind: [`Folder`], and the
//! check that every migration of a catalog can follow the ones before it.

mod catalog;
mod error;
mod finish;
mod folder;
mod generated;
mod keys;
mod names;
mod spell;
mod state;
mod step;
mod tables;
mod types;

#[cfg(test)]
mod tests;

pub use error::{FoldError, FoldErrorKind, PlanSource, SchemaObject};
pub use folder::Folder;

pub(crate) use state::{Context, Mode};
