//! Folding plans into the schema they leave behind: [`Folder`], and the
//! check that every migration of a catalog can follow the ones before it.

mod bits;
mod catalog;
mod columns;
mod covered;
mod declared;
mod doubt;
mod enum_bits;
mod enums;
mod error;
mod expression;
mod finish;
mod folder;
mod generated;
mod graves;
mod index;
mod indexes;
mod keys;
mod keywords;
mod label_bit;
mod labels;
mod marks;
mod members;
mod mysql;
mod names;
mod parts;
mod refusal;
mod remade;
mod spell;
#[cfg(feature = "schema")]
mod sql;
mod sqlite;
mod state;
mod step;
mod stored;
mod strays;
mod tables;
mod types;
#[cfg(not(feature = "schema"))]
mod unread;

#[cfg(test)]
mod tests;

pub use declared::{
    CoveredBody, DeclaredColumn, DeclaredEnum, DeclaredForm, DeclaredLabel, Followed, UnnamedSet,
};
pub use error::{FoldError, FoldErrorKind, PlanSource, SchemaObject};
pub use folder::Folder;
pub use label_bit::BitDoubt;
pub use marks::{DeclaredAttributes, DeclaredItem};
pub use refusal::SqlStatement;
#[cfg(feature = "schema")]
pub use sql::SyntaxError;

use graves::Graves;
#[cfg(feature = "schema")]
use sql::Reader;
#[cfg(not(feature = "schema"))]
use unread::Reader;

pub(crate) use state::{Context, Mode, Unknown};
