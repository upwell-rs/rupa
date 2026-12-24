//! `#[derive(Model)]` input: the base, the global joins and the fields.

mod attr;
mod field;
mod flags;
mod join;
mod loaded;
mod model;
mod write;

pub(super) use self::flags::FieldWrites;
pub(super) use self::model::{FieldKind, Loaded, ModelField, ReadModel};
pub(super) use self::write::{WriteKeyword, WriteOption};
